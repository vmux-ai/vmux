use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::local_fs::LocalFs;
use crate::{DotfilesManifest, ToolsManifest};

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum LegacyMcpTransport {
    #[default]
    Stdio,
    Http,
    Sse,
}

#[derive(Default, Deserialize)]
struct LegacyMcpManifest {
    #[serde(default)]
    servers: BTreeMap<String, LegacyMcpServer>,
}

#[derive(Deserialize)]
struct LegacyMcpServer {
    transport: LegacyMcpTransport,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    header_env: BTreeMap<String, String>,
    #[serde(default)]
    bearer_token_env_var: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct MigratedMcpConfigFile {
    #[serde(default = "LegacyToolsMigration::default_version")]
    version: u32,
    #[serde(default)]
    servers: BTreeMap<String, ron::Value>,
}

#[derive(Serialize)]
enum MigratedMcpServerOverride {
    Define(MigratedMcpServerSpec),
}

#[derive(Serialize)]
enum MigratedMcpAuthSpec {
    None,
}

#[derive(Serialize)]
enum MigratedMcpDisclosure {
    Compact,
}

#[derive(Serialize)]
enum MigratedMcpServerSpec {
    Stdio {
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
        cwd: Option<String>,
        enabled: bool,
        agents: Vec<String>,
        disclosure: MigratedMcpDisclosure,
    },
    Http {
        url: String,
        headers: BTreeMap<String, String>,
        header_env: BTreeMap<String, String>,
        bearer_token_env_var: Option<String>,
        auth: MigratedMcpAuthSpec,
        enabled: bool,
        agents: Vec<String>,
        disclosure: MigratedMcpDisclosure,
    },
    Sse {
        url: String,
        headers: BTreeMap<String, String>,
        header_env: BTreeMap<String, String>,
        bearer_token_env_var: Option<String>,
        auth: MigratedMcpAuthSpec,
        enabled: bool,
        agents: Vec<String>,
        disclosure: MigratedMcpDisclosure,
    },
}

#[derive(Deserialize)]
struct LegacyToolsManifest {
    #[serde(default = "LegacyToolsMigration::default_version")]
    version: u32,
    #[serde(default)]
    packages: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    mcp: LegacyMcpManifest,
    #[serde(default)]
    dotfiles: DotfilesManifest,
}

pub struct LegacyToolsMigration;

impl LegacyToolsMigration {
    const LEGACY_TOOLS_FILE: &'static str = "tools.toml";
    const LEGACY_REGISTRY_FILE: &'static str = "registry.toml";
    const MAX_LEGACY_BYTES: u64 = 2 * 1024 * 1024;

    fn default_version() -> u32 {
        1
    }

    pub fn migrate_config_dir(config_dir: &Path) -> Result<(), String> {
        Self::migrate_config_dir_with_mode(config_dir, false)
    }

    pub(crate) fn migrate_config_dir_for_write(config_dir: &Path) -> Result<(), String> {
        Self::migrate_config_dir_with_mode(config_dir, true)
    }

    fn migrate_config_dir_with_mode(config_dir: &Path, strict: bool) -> Result<(), String> {
        let registry_dir = config_dir.join("registry");
        let tools_dir = config_dir.join("tools");
        let tools_ron = config_dir.join("tools.ron");
        let legacy_tools = tools_dir.join(Self::LEGACY_TOOLS_FILE);
        let legacy_registry = tools_dir.join(Self::LEGACY_REGISTRY_FILE);
        let has_registry_dir = registry_dir.symlink_metadata().is_ok();
        let has_legacy_file =
            legacy_tools.symlink_metadata().is_ok() || legacy_registry.symlink_metadata().is_ok();
        if !has_registry_dir && (tools_ron.exists() || !has_legacy_file) {
            return Ok(());
        }
        let lock = vmux_path::FileLock::open_regular(config_dir.join(".tools.ron.lock"))
            .map_err(|error| error.to_string())?;
        vmux_path::FileLock::lock_exclusive(&lock).map_err(|error| error.to_string())?;
        if registry_dir.symlink_metadata().is_ok() {
            if tools_dir.symlink_metadata().is_ok() {
                return Err(format!(
                    "cannot migrate {} because {} already exists",
                    registry_dir.display(),
                    tools_dir.display()
                ));
            }
            LocalFs::rename(&registry_dir, &tools_dir).map_err(|error| error.to_string())?;
        }
        if tools_ron.exists() {
            return Ok(());
        }
        let legacy_source = if legacy_tools.symlink_metadata().is_ok() {
            legacy_tools
        } else if legacy_registry.symlink_metadata().is_ok() {
            legacy_registry
        } else {
            return Ok(());
        };
        Self::migrate_legacy_file(config_dir, &tools_ron, &legacy_source, strict)
    }

    fn migrate_legacy_file(
        config_dir: &Path,
        tools_ron: &Path,
        legacy_source: &Path,
        strict: bool,
    ) -> Result<(), String> {
        let raw = match vmux_path::BoundedFile::read_regular_to_string(
            legacy_source,
            Self::MAX_LEGACY_BYTES,
        ) {
            Ok(raw) => raw,
            Err(error) => {
                let message = format!(
                    "failed to read legacy tool manifest {}; leaving file untouched: {error}",
                    legacy_source.display()
                );
                if strict {
                    return Err(message);
                }
                bevy::log::warn!("{message}");
                return Ok(());
            }
        };
        let legacy = match toml::from_str::<LegacyToolsManifest>(&raw) {
            Ok(manifest) if manifest.version == 1 => manifest,
            Ok(manifest) => {
                let message = format!(
                    "unsupported legacy tool manifest version {} in {}; leaving file untouched",
                    manifest.version,
                    legacy_source.display()
                );
                if strict {
                    return Err(message);
                }
                bevy::log::warn!("{message}");
                return Ok(());
            }
            Err(error) => {
                let message = format!(
                    "failed to parse legacy tool manifest {}; leaving file untouched: {error}",
                    legacy_source.display()
                );
                if strict {
                    return Err(message);
                }
                bevy::log::warn!("{message}");
                return Ok(());
            }
        };
        if !legacy.mcp.servers.is_empty() {
            McpConfigMerge(config_dir).merge_legacy(&legacy.mcp);
        }
        let manifest = ToolsManifest {
            version: 1,
            packages: legacy.packages,
            dotfiles: legacy.dotfiles,
        };
        let encoded = String::try_from(&manifest)?;
        vmux_path::AtomicFile::write(tools_ron, encoded.as_bytes())
            .map_err(|error| error.to_string())?;
        let mut backup = legacy_source.as_os_str().to_os_string();
        backup.push(".migrated");
        if let Err(error) = LocalFs::rename(legacy_source, Path::new(&backup)) {
            bevy::log::warn!(
                "failed to rename migrated legacy manifest {}: {error}",
                legacy_source.display()
            );
        }
        Ok(())
    }
}

struct McpConfigMerge<'a>(&'a Path);

impl McpConfigMerge<'_> {
    fn merge_legacy(&self, legacy_mcp: &LegacyMcpManifest) {
        let mcp_path = self.0.join("mcp.ron");
        let mut config = match vmux_path::BoundedFile::read_optional_regular_to_string(
            &mcp_path,
            LegacyToolsMigration::MAX_LEGACY_BYTES,
        ) {
            Ok(Some(existing)) => match ron::from_str::<MigratedMcpConfigFile>(&existing) {
                Ok(parsed) if parsed.version == 1 => parsed,
                Ok(parsed) => {
                    bevy::log::warn!(
                        "existing {} has unsupported version {}; skipping legacy MCP migration",
                        mcp_path.display(),
                        parsed.version
                    );
                    return;
                }
                Err(error) => {
                    bevy::log::warn!(
                        "existing {} is unreadable ({error}); skipping legacy MCP migration",
                        mcp_path.display()
                    );
                    return;
                }
            },
            Ok(None) => MigratedMcpConfigFile {
                version: 1,
                servers: BTreeMap::new(),
            },
            Err(error) => {
                bevy::log::warn!(
                    "failed to read {} ({error}); skipping legacy MCP migration",
                    mcp_path.display()
                );
                return;
            }
        };
        let mut changed = false;
        for (id, server) in &legacy_mcp.servers {
            if id == "vmux" || id.trim().is_empty() || id.contains('\0') || id.contains("__") {
                continue;
            }
            let Ok(spec) = MigratedMcpServerSpec::try_from(server) else {
                continue;
            };
            let entry = MigratedMcpServerOverride::Define(spec);
            let Ok(encoded_entry) = ron::to_string(&entry) else {
                continue;
            };
            let Ok(value) = ron::from_str::<ron::Value>(&encoded_entry) else {
                continue;
            };
            if let std::collections::btree_map::Entry::Vacant(slot) =
                config.servers.entry(id.clone())
            {
                slot.insert(value);
                changed = true;
            }
        }
        if !changed {
            return;
        }
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        match ron::ser::to_string_pretty(&config, pretty) {
            Ok(mut encoded) => {
                encoded.push('\n');
                if let Err(error) = vmux_path::AtomicFile::write(&mcp_path, encoded.as_bytes()) {
                    bevy::log::warn!("failed to write migrated {}: {error}", mcp_path.display());
                }
            }
            Err(error) => {
                bevy::log::warn!("failed to encode migrated mcp.ron: {error}");
            }
        }
    }
}

impl TryFrom<&LegacyMcpServer> for MigratedMcpServerSpec {
    type Error = ();

    fn try_from(server: &LegacyMcpServer) -> Result<Self, Self::Error> {
        match server.transport {
            LegacyMcpTransport::Stdio => Ok(Self::Stdio {
                command: server.command.clone().ok_or(())?,
                args: server.args.clone(),
                env: server.env.clone(),
                cwd: server.cwd.clone(),
                enabled: true,
                agents: Vec::new(),
                disclosure: MigratedMcpDisclosure::Compact,
            }),
            LegacyMcpTransport::Http => Ok(Self::Http {
                url: server.url.clone().ok_or(())?,
                headers: server.headers.clone(),
                header_env: server.header_env.clone(),
                bearer_token_env_var: server.bearer_token_env_var.clone(),
                auth: MigratedMcpAuthSpec::None,
                enabled: true,
                agents: Vec::new(),
                disclosure: MigratedMcpDisclosure::Compact,
            }),
            LegacyMcpTransport::Sse => Ok(Self::Sse {
                url: server.url.clone().ok_or(())?,
                headers: server.headers.clone(),
                header_env: server.header_env.clone(),
                bearer_token_env_var: server.bearer_token_env_var.clone(),
                auth: MigratedMcpAuthSpec::None,
                enabled: true,
                agents: Vec::new(),
                disclosure: MigratedMcpDisclosure::Compact,
            }),
        }
    }
}
