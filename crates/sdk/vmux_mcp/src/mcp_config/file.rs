use std::collections::BTreeMap;
use std::fmt::Write;

use ring::digest::{SHA256, digest};
use ron::ser::{PrettyConfig, to_string_pretty};
use serde::{Deserialize, Serialize};

use super::{AuthSpec, Disclosure, McpConfigError, ServerOverride, ServerSpec};
use crate::{Manifest, ServerManifest, Transport};

impl TryFrom<&ServerManifest> for ServerSpec {
    type Error = &'static str;

    fn try_from(manifest: &ServerManifest) -> Result<Self, Self::Error> {
        match manifest.transport {
            Transport::Stdio => Ok(Self::Stdio {
                command: manifest
                    .command
                    .clone()
                    .ok_or("stdio MCP server is missing command")?,
                args: manifest.args.clone(),
                env: manifest.env.clone(),
                cwd: manifest.cwd.clone(),
                enabled: true,
                agents: Vec::new(),
                disclosure: Disclosure::Compact,
            }),
            Transport::Http => Ok(Self::Http {
                url: manifest
                    .url
                    .clone()
                    .ok_or("remote MCP server is missing url")?,
                headers: manifest.headers.clone(),
                header_env: manifest.header_env.clone(),
                bearer_token_env_var: manifest.bearer_token_env_var.clone(),
                auth: AuthSpec::None,
                enabled: true,
                agents: Vec::new(),
                disclosure: Disclosure::Compact,
            }),
            Transport::Sse => Ok(Self::Sse {
                url: manifest
                    .url
                    .clone()
                    .ok_or("remote MCP server is missing url")?,
                headers: manifest.headers.clone(),
                header_env: manifest.header_env.clone(),
                bearer_token_env_var: manifest.bearer_token_env_var.clone(),
                auth: AuthSpec::None,
                enabled: true,
                agents: Vec::new(),
                disclosure: Disclosure::Compact,
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConfigFile {
    pub version: u32,
    pub servers: BTreeMap<String, ServerOverride>,
}

impl Default for ConfigFile {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            servers: BTreeMap::new(),
        }
    }
}

impl ConfigFile {
    const VERSION: u32 = 1;
}

pub struct ValidatedServerId(pub String);

impl TryFrom<&str> for ValidatedServerId {
    type Error = McpConfigError;

    fn try_from(id: &str) -> Result<Self, Self::Error> {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return Err(McpConfigError::EmptyServerId);
        }
        if trimmed == "vmux" {
            return Err(McpConfigError::ReservedServerId);
        }
        if trimmed.contains('\0') {
            return Err(McpConfigError::InvalidServerIdChar);
        }
        if trimmed.contains("__") {
            return Err(McpConfigError::ServerIdContainsSeparator);
        }
        Ok(Self(trimmed.to_string()))
    }
}

impl TryFrom<&str> for ConfigFile {
    type Error = McpConfigError;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let mut config: Self =
            ron::from_str(source).map_err(|error| McpConfigError::Parse(error.to_string()))?;
        if config.version != Self::VERSION {
            return Err(McpConfigError::UnsupportedConfigVersion(config.version));
        }
        config
            .servers
            .retain(|id, _| id == id.trim() && ValidatedServerId::try_from(id.as_str()).is_ok());
        Ok(config)
    }
}

impl From<&Manifest> for ConfigFile {
    fn from(manifest: &Manifest) -> Self {
        let mut servers = BTreeMap::new();
        for (id, server) in &manifest.servers {
            if id == "vmux" || id.trim().is_empty() {
                continue;
            }
            if let Ok(spec) = ServerSpec::try_from(server) {
                servers.insert(id.clone(), ServerOverride::Define(spec));
            }
        }
        Self {
            version: Self::VERSION,
            servers,
        }
    }
}

impl TryFrom<&ConfigFile> for String {
    type Error = String;

    fn try_from(config: &ConfigFile) -> Result<Self, Self::Error> {
        let mut config = config.clone();
        config.version = ConfigFile::VERSION;
        config
            .servers
            .retain(|id, _| id == id.trim() && ValidatedServerId::try_from(id.as_str()).is_ok());
        let pretty = PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text = to_string_pretty(&config, pretty).map_err(|error| error.to_string())?;
        text.push('\n');
        Ok(text)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfigScope {
    #[default]
    Global,
    Profile,
    Project,
    ProjectLocal,
}

impl From<ConfigScope> for &'static str {
    fn from(scope: ConfigScope) -> Self {
        match scope {
            ConfigScope::Global => "global · mcp.ron",
            ConfigScope::Profile => "profile · mcp.ron",
            ConfigScope::Project => "project · .vmux/mcp.ron",
            ConfigScope::ProjectLocal => "local · .vmux/mcp.local.ron",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrustStore {
    pub version: u32,
    pub repositories: BTreeMap<String, BTreeMap<String, String>>,
}

impl Default for TrustStore {
    fn default() -> Self {
        Self {
            version: ConfigFile::VERSION,
            repositories: BTreeMap::new(),
        }
    }
}

pub struct ServerEntryDigest(pub String);

impl TryFrom<&ServerOverride> for ServerEntryDigest {
    type Error = McpConfigError;

    fn try_from(entry: &ServerOverride) -> Result<Self, Self::Error> {
        let canonical =
            ron::to_string(entry).map_err(|error| McpConfigError::Serialize(error.to_string()))?;
        let hash = digest(&SHA256, canonical.as_bytes());
        let mut hex = String::with_capacity(hash.as_ref().len() * 2);
        for byte in hash.as_ref() {
            let _ = write!(&mut hex, "{byte:02x}");
        }
        Ok(Self(hex))
    }
}

impl TryFrom<&str> for TrustStore {
    type Error = McpConfigError;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let store: Self =
            ron::from_str(source).map_err(|error| McpConfigError::Parse(error.to_string()))?;
        if store.version != ConfigFile::VERSION {
            return Err(McpConfigError::UnsupportedTrustVersion(store.version));
        }
        Ok(store)
    }
}

pub(super) struct TrustEvaluation(
    pub(super) bool,
    pub(super) Option<String>,
    pub(super) Option<String>,
);

impl From<(&TrustStore, &Option<String>, &str, &ServerOverride)> for TrustEvaluation {
    fn from(
        (store, repo_root, server_id, entry): (&TrustStore, &Option<String>, &str, &ServerOverride),
    ) -> Self {
        let entry_digest = ServerEntryDigest::try_from(entry)
            .ok()
            .map(|digest| digest.0);
        let is_trusted = |repo: &str, expected: &str| {
            store
                .repositories
                .get(repo)
                .and_then(|servers| servers.get(server_id))
                .is_some_and(|saved| saved == expected)
        };
        let legacy_digest = || -> Option<String> {
            let (enabled, agents, disclosure) = match entry {
                ServerOverride::Define(
                    ServerSpec::Http {
                        auth: AuthSpec::None,
                        enabled,
                        agents,
                        disclosure,
                        ..
                    }
                    | ServerSpec::Sse {
                        auth: AuthSpec::None,
                        enabled,
                        agents,
                        disclosure,
                        ..
                    },
                ) => (enabled, agents, disclosure),
                _ => return None,
            };
            let canonical = ron::to_string(entry).ok()?;
            let agents_ron = ron::to_string(agents).ok()?;
            let disclosure_ron = ron::to_string(disclosure).ok()?;
            let tail =
                format!(",enabled:{enabled},agents:{agents_ron},disclosure:{disclosure_ron}))");
            let head = canonical.strip_suffix(&tail)?;
            let prefix = head.strip_suffix(",auth:r#None")?;
            let legacy = format!("{prefix},auth:None{tail}");
            let hash = digest(&SHA256, legacy.as_bytes());
            let mut hex = String::with_capacity(hash.as_ref().len() * 2);
            for byte in hash.as_ref() {
                let _ = write!(&mut hex, "{byte:02x}");
            }
            Some(hex)
        };
        let approved = match (repo_root, &entry_digest) {
            (Some(repo), Some(digest)) => {
                is_trusted(repo, digest)
                    || legacy_digest().is_some_and(|legacy| is_trusted(repo, &legacy))
            }
            _ => false,
        };
        Self(approved, entry_digest, repo_root.clone())
    }
}

impl TryFrom<&TrustStore> for String {
    type Error = String;

    fn try_from(store: &TrustStore) -> Result<Self, Self::Error> {
        let mut store = store.clone();
        store.version = ConfigFile::VERSION;
        let pretty = PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text = to_string_pretty(&store, pretty).map_err(|error| error.to_string())?;
        text.push('\n');
        Ok(text)
    }
}
