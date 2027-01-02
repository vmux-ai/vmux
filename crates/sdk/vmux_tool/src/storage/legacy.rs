use std::collections::{BTreeMap, btree_map::Entry};
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize};
use toml::de;
use vmux_path::{
    AtomicEncoded, BlockingExclusiveFileLock, BoundedRegular, FileCodecError, FileLock,
};

use super::io::Migrated;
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
#[serde(transparent)]
struct DefaultVersionOne(u32);

impl Default for DefaultVersionOne {
    fn default() -> Self {
        Self(1)
    }
}

#[derive(Serialize, Deserialize)]
struct MigratedMcpConfigFile {
    #[serde(default)]
    version: DefaultVersionOne,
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
    #[serde(default)]
    version: DefaultVersionOne,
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

impl Error for LegacyMigrationError {}

impl From<io::Error> for LegacyMigrationError {
    fn from(error: io::Error) -> Self {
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

impl From<(&Path, FileCodecError<de::Error>)> for LegacyMigrationError {
    fn from((path, error): (&Path, FileCodecError<de::Error>)) -> Self {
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

pub struct LegacyToolsMigration<'a>(pub &'a Path);

impl LegacyToolsMigration<'_> {
    const LEGACY_TOOLS_FILE: &'static str = "tools.toml";
    const LEGACY_REGISTRY_FILE: &'static str = "registry.toml";
    const MAX_LEGACY_BYTES: u64 = 2 * 1024 * 1024;
}

impl TryFrom<&LegacyToolsMigration<'_>> for Migrated {
    type Error = LegacyMigrationError;

    fn try_from(migration: &LegacyToolsMigration<'_>) -> Result<Self, Self::Error> {
        Self::try_from((migration, false))
    }
}

impl TryFrom<(&LegacyToolsMigration<'_>, bool)> for Migrated {
    type Error = LegacyMigrationError;

    fn try_from(
        (migration, strict): (&LegacyToolsMigration<'_>, bool),
    ) -> Result<Self, Self::Error> {
        let registry_dir = migration.0.join("registry");
        let tools_dir = migration.0.join("tools");
        let tools_ron = migration.0.join("tools.ron");
        let legacy_tools = tools_dir.join(LegacyToolsMigration::LEGACY_TOOLS_FILE);
        let legacy_registry = tools_dir.join(LegacyToolsMigration::LEGACY_REGISTRY_FILE);
        let has_registry_dir = registry_dir.symlink_metadata().is_ok();
        let has_legacy_file =
            legacy_tools.symlink_metadata().is_ok() || legacy_registry.symlink_metadata().is_ok();
        if !has_registry_dir && (tools_ron.exists() || !has_legacy_file) {
            return Ok(Self);
        }
        let lock = FileLock::try_from((migration.0.join(".tools.ron.lock")).as_ref())
            .map(|lock| lock.0)?;
        BlockingExclusiveFileLock::try_from(&lock).map(|_| ())?;
        if registry_dir.symlink_metadata().is_ok() {
            if tools_dir.symlink_metadata().is_ok() {
                return Err(LegacyMigrationError::TargetAlreadyExists {
                    source: registry_dir,
                    target: tools_dir,
                });
            }
            fs::rename(&registry_dir, &tools_dir)?;
        }
        if tools_ron.exists() {
            return Ok(Self);
        }
        let legacy_source = if legacy_tools.symlink_metadata().is_ok() {
            legacy_tools
        } else if legacy_registry.symlink_metadata().is_ok() {
            legacy_registry
        } else {
            return Ok(Self);
        };
        let parsed = String::try_from(BoundedRegular(
            legacy_source.as_ref(),
            LegacyToolsMigration::MAX_LEGACY_BYTES,
        ))
        .map_err(FileCodecError::Io)
        .and_then(|text| {
            let raw: &str = &text;
            (toml::from_str::<LegacyToolsManifest>(raw)).map_err(FileCodecError::Decode)
        })
        .map_err(|error| LegacyMigrationError::from((legacy_source.as_path(), error)))
        .and_then(|manifest| {
            if manifest.version.0 == 1 {
                Ok(manifest)
            } else {
                Err(LegacyMigrationError::UnsupportedVersion {
                    version: manifest.version.0,
                    path: legacy_source.clone(),
                })
            }
        });
        let legacy = match parsed {
            Ok(legacy) => legacy,
            Err(failure) if strict => return Err(failure),
            Err(failure) => {
                bevy_log::warn!("{failure}");
                return Ok(Self);
            }
        };
        if !legacy.mcp.servers.is_empty() {
            let _ = bool::from(McpConfigMerge {
                config_dir: migration.0,
                legacy_mcp: &legacy.mcp,
            });
        }
        let manifest = ToolsManifest {
            version: 1,
            packages: legacy.packages,
            dotfiles: legacy.dotfiles,
        };
        AtomicEncoded::try_from((
            tools_ron.as_path(),
            &manifest,
            |manifest: &ToolsManifest| String::try_from(manifest),
        ))
        .map(|_| ())?;
        let mut backup = legacy_source.as_os_str().to_os_string();
        backup.push(".migrated");
        if let Err(error) = fs::rename(&legacy_source, Path::new(&backup)) {
            bevy_log::warn!(
                "failed to rename migrated legacy manifest {}: {error}",
                legacy_source.display()
            );
        }
        Ok(Self)
    }
}

struct McpConfigMerge<'a> {
    config_dir: &'a Path,
    legacy_mcp: &'a LegacyMcpManifest,
}

impl From<McpConfigMerge<'_>> for bool {
    fn from(merge: McpConfigMerge<'_>) -> Self {
        let mcp_path = merge.config_dir.join("mcp.ron");
        let mut config = match Option::<String>::try_from(BoundedRegular(
            mcp_path.as_ref(),
            LegacyToolsMigration::MAX_LEGACY_BYTES,
        ))
        .map_err(FileCodecError::Io)
        .and_then(|opt| {
            opt.map(|text| {
                let raw: &str = &text;
                (ron::from_str::<MigratedMcpConfigFile>(raw)).map_err(FileCodecError::Decode)
            })
            .transpose()
        }) {
            Ok(Some(parsed)) if parsed.version.0 == 1 => parsed,
            Ok(Some(parsed)) => {
                bevy_log::warn!(
                    "existing {} has unsupported version {}; skipping legacy MCP migration",
                    mcp_path.display(),
                    parsed.version.0
                );
                return false;
            }
            Ok(None) => MigratedMcpConfigFile {
                version: DefaultVersionOne(1),
                servers: BTreeMap::new(),
            },
            Err(FileCodecError::Decode(error) | FileCodecError::Encode(error)) => {
                bevy_log::warn!(
                    "existing {} is unreadable ({error}); skipping legacy MCP migration",
                    mcp_path.display()
                );
                return false;
            }
            Err(FileCodecError::Io(error)) => {
                bevy_log::warn!(
                    "failed to read {} ({error}); skipping legacy MCP migration",
                    mcp_path.display()
                );
                return false;
            }
        };
        let mut changed = false;
        for (id, server) in &merge.legacy_mcp.servers {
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
            if let Entry::Vacant(slot) = config.servers.entry(id.clone()) {
                slot.insert(value);
                changed = true;
            }
        }
        if !changed {
            return false;
        }
        let pretty = PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        if let Err(error) = AtomicEncoded::try_from((
            mcp_path.as_path(),
            &config,
            |config: &MigratedMcpConfigFile| {
                ser::to_string_pretty(config, pretty).map(|encoded| format!("{encoded}\n"))
            },
        ))
        .map(|_| ())
        {
            match error {
                FileCodecError::Io(error) => {
                    bevy_log::warn!("failed to write migrated {}: {error}", mcp_path.display());
                }
                FileCodecError::Encode(error) | FileCodecError::Decode(error) => {
                    bevy_log::warn!("failed to encode migrated mcp.ron: {error}");
                }
            }
        }
        true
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
