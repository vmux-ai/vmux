use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use vmux_path::{AtomicFile, BoundedFile, FileCodecError};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LegacyMigrationError {
    Io(String),
    TargetAlreadyExists { source: PathBuf, target: PathBuf },
    ReadFailed { path: PathBuf, detail: String },
    UnsupportedVersion { version: u32, path: PathBuf },
    ParseFailed { path: PathBuf, detail: String },
    Encode(String),
}

impl fmt::Display for LegacyMigrationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(detail) | Self::Encode(detail) => formatter.write_str(detail),
            Self::TargetAlreadyExists { source, target } => write!(
                formatter,
                "cannot migrate {} because {} already exists",
                source.display(),
                target.display()
            ),
            Self::ReadFailed { path, detail } => write!(
                formatter,
                "failed to read legacy tool manifest {}; leaving file untouched: {detail}",
                path.display()
            ),
            Self::UnsupportedVersion { version, path } => write!(
                formatter,
                "unsupported legacy tool manifest version {version} in {}; leaving file untouched",
                path.display()
            ),
            Self::ParseFailed { path, detail } => write!(
                formatter,
                "failed to parse legacy tool manifest {}; leaving file untouched: {detail}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for LegacyMigrationError {}

impl From<std::io::Error> for LegacyMigrationError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

impl From<FileCodecError<String>> for LegacyMigrationError {
    fn from(error: FileCodecError<String>) -> Self {
        match error {
            FileCodecError::Io(error) => Self::from(error),
            FileCodecError::Encode(error) | FileCodecError::Decode(error) => Self::Encode(error),
        }
    }
}

impl From<(&Path, FileCodecError<toml::de::Error>)> for LegacyMigrationError {
    fn from((path, error): (&Path, FileCodecError<toml::de::Error>)) -> Self {
        match error {
            FileCodecError::Io(error) => Self::ReadFailed {
                path: path.to_path_buf(),
                detail: error.to_string(),
            },
            FileCodecError::Decode(error) | FileCodecError::Encode(error) => Self::ParseFailed {
                path: path.to_path_buf(),
                detail: error.to_string(),
            },
        }
    }
}

pub struct LegacyToolsMigration;

impl LegacyToolsMigration {
    const LEGACY_TOOLS_FILE: &'static str = "tools.toml";
    const LEGACY_REGISTRY_FILE: &'static str = "registry.toml";
    const MAX_LEGACY_BYTES: u64 = 2 * 1024 * 1024;

    fn default_version() -> u32 {
        1
    }

    pub fn migrate_config_dir(config_dir: &Path) -> Result<(), LegacyMigrationError> {
        Self::migrate_config_dir_with_mode(config_dir, false)
    }

    pub(crate) fn migrate_config_dir_for_write(
        config_dir: &Path,
    ) -> Result<(), LegacyMigrationError> {
        Self::migrate_config_dir_with_mode(config_dir, true)
    }

    fn migrate_config_dir_with_mode(
        config_dir: &Path,
        strict: bool,
    ) -> Result<(), LegacyMigrationError> {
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
        let lock = vmux_path::FileLock::open_regular(config_dir.join(".tools.ron.lock"))?;
        vmux_path::FileLock::lock_exclusive(&lock)?;
        if registry_dir.symlink_metadata().is_ok() {
            if tools_dir.symlink_metadata().is_ok() {
                return Err(LegacyMigrationError::TargetAlreadyExists {
                    source: registry_dir,
                    target: tools_dir,
                });
            }
            LocalFs::rename(&registry_dir, &tools_dir)?;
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
    ) -> Result<(), LegacyMigrationError> {
        let parsed = BoundedFile::read_decoded_str(legacy_source, Self::MAX_LEGACY_BYTES, |raw| {
            toml::from_str::<LegacyToolsManifest>(raw)
        })
        .map_err(|error| LegacyMigrationError::from((legacy_source, error)))
        .and_then(|manifest| {
            if manifest.version == 1 {
                Ok(manifest)
            } else {
                Err(LegacyMigrationError::UnsupportedVersion {
                    version: manifest.version,
                    path: legacy_source.to_path_buf(),
                })
            }
        });
        let legacy = match parsed {
            Ok(legacy) => legacy,
            Err(failure) if strict => return Err(failure),
            Err(failure) => {
                bevy::log::warn!("{failure}");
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
        AtomicFile::write_encoded(tools_ron, &manifest, |manifest| String::try_from(manifest))?;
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
        let mut config = match BoundedFile::read_optional_decoded_str(
            &mcp_path,
            LegacyToolsMigration::MAX_LEGACY_BYTES,
            |raw| ron::from_str::<MigratedMcpConfigFile>(raw),
        ) {
            Ok(Some(parsed)) if parsed.version == 1 => parsed,
            Ok(Some(parsed)) => {
                bevy::log::warn!(
                    "existing {} has unsupported version {}; skipping legacy MCP migration",
                    mcp_path.display(),
                    parsed.version
                );
                return;
            }
            Ok(None) => MigratedMcpConfigFile {
                version: 1,
                servers: BTreeMap::new(),
            },
            Err(FileCodecError::Decode(error) | FileCodecError::Encode(error)) => {
                bevy::log::warn!(
                    "existing {} is unreadable ({error}); skipping legacy MCP migration",
                    mcp_path.display()
                );
                return;
            }
            Err(FileCodecError::Io(error)) => {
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
        if let Err(error) = AtomicFile::write_encoded(&mcp_path, &config, |config| {
            ron::ser::to_string_pretty(config, pretty).map(|encoded| format!("{encoded}\n"))
        }) {
            match error {
                FileCodecError::Io(error) => {
                    bevy::log::warn!("failed to write migrated {}: {error}", mcp_path.display());
                }
                FileCodecError::Encode(error) | FileCodecError::Decode(error) => {
                    bevy::log::warn!("failed to encode migrated mcp.ron: {error}");
                }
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
