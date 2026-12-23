use std::collections::BTreeMap;
use std::fmt::Write;

use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};

use super::{McpAuthSpec, McpConfigError, McpDisclosure, McpServerOverride, McpServerSpec};
use crate::{McpManifest, McpServerManifest, McpTransport};

impl TryFrom<&McpServerManifest> for McpServerSpec {
    type Error = &'static str;

    fn try_from(manifest: &McpServerManifest) -> Result<Self, Self::Error> {
        match manifest.transport {
            McpTransport::Stdio => Ok(Self::Stdio {
                command: manifest
                    .command
                    .clone()
                    .ok_or("stdio MCP server is missing command")?,
                args: manifest.args.clone(),
                env: manifest.env.clone(),
                cwd: manifest.cwd.clone(),
                enabled: true,
                agents: Vec::new(),
                disclosure: McpDisclosure::Compact,
            }),
            McpTransport::Http => Ok(Self::Http {
                url: manifest
                    .url
                    .clone()
                    .ok_or("remote MCP server is missing url")?,
                headers: manifest.headers.clone(),
                header_env: manifest.header_env.clone(),
                bearer_token_env_var: manifest.bearer_token_env_var.clone(),
                auth: McpAuthSpec::None,
                enabled: true,
                agents: Vec::new(),
                disclosure: McpDisclosure::Compact,
            }),
            McpTransport::Sse => Ok(Self::Sse {
                url: manifest
                    .url
                    .clone()
                    .ok_or("remote MCP server is missing url")?,
                headers: manifest.headers.clone(),
                header_env: manifest.header_env.clone(),
                bearer_token_env_var: manifest.bearer_token_env_var.clone(),
                auth: McpAuthSpec::None,
                enabled: true,
                agents: Vec::new(),
                disclosure: McpDisclosure::Compact,
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpConfigFile {
    #[serde(default = "McpConfigFile::default_version")]
    pub version: u32,
    #[serde(default)]
    pub servers: BTreeMap<String, McpServerOverride>,
}

impl Default for McpConfigFile {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            servers: BTreeMap::new(),
        }
    }
}

impl McpConfigFile {
    const VERSION: u32 = 1;

    fn default_version() -> u32 {
        Self::VERSION
    }

    pub fn parse(source: &str) -> Result<Self, McpConfigError> {
        let mut config: Self =
            ron::from_str(source).map_err(|error| McpConfigError::Parse(error.to_string()))?;
        if config.version != Self::VERSION {
            return Err(McpConfigError::UnsupportedConfigVersion(config.version));
        }
        config.normalize();
        Ok(config)
    }

    pub fn from_legacy(manifest: &McpManifest) -> Self {
        let mut servers = BTreeMap::new();
        for (id, server) in &manifest.servers {
            if id == "vmux" || id.trim().is_empty() {
                continue;
            }
            if let Ok(spec) = McpServerSpec::try_from(server) {
                servers.insert(id.clone(), McpServerOverride::Define(spec));
            }
        }
        Self {
            version: Self::VERSION,
            servers,
        }
    }

    pub fn validate_server_id(id: &str) -> Result<String, McpConfigError> {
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
        Ok(trimmed.to_string())
    }

    pub fn normalize(&mut self) {
        self.servers
            .retain(|id, _| id == id.trim() && Self::validate_server_id(id).is_ok());
    }
}

impl TryFrom<&McpConfigFile> for String {
    type Error = String;

    fn try_from(config: &McpConfigFile) -> Result<Self, Self::Error> {
        let mut config = config.clone();
        config.version = McpConfigFile::VERSION;
        config.normalize();
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text =
            ron::ser::to_string_pretty(&config, pretty).map_err(|error| error.to_string())?;
        text.push('\n');
        Ok(text)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpConfigScope {
    #[default]
    Global,
    Profile,
    Project,
    ProjectLocal,
}

impl McpConfigScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Global => "global · mcp.ron",
            Self::Profile => "profile · mcp.ron",
            Self::Project => "project · .vmux/mcp.ron",
            Self::ProjectLocal => "local · .vmux/mcp.local.ron",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpTrustStore {
    #[serde(default = "McpConfigFile::default_version")]
    pub version: u32,
    #[serde(default)]
    pub repositories: BTreeMap<String, BTreeMap<String, String>>,
}

impl McpTrustStore {
    pub fn parse(source: &str) -> Result<Self, McpConfigError> {
        let store: Self =
            ron::from_str(source).map_err(|error| McpConfigError::Parse(error.to_string()))?;
        if store.version != McpConfigFile::VERSION {
            return Err(McpConfigError::UnsupportedTrustVersion(store.version));
        }
        Ok(store)
    }

    pub fn is_trusted(&self, repo_root: &str, server_id: &str, expected: &str) -> bool {
        self.repositories
            .get(repo_root)
            .and_then(|servers| servers.get(server_id))
            .is_some_and(|saved| saved == expected)
    }

    pub fn trust(&mut self, repo_root: String, server_id: String, entry_digest: String) {
        self.repositories
            .entry(repo_root)
            .or_default()
            .insert(server_id, entry_digest);
    }

    pub fn digest_entry(entry: &McpServerOverride) -> Result<String, McpConfigError> {
        let canonical =
            ron::to_string(entry).map_err(|error| McpConfigError::Serialize(error.to_string()))?;
        Ok(Self::sha256_hex(canonical.as_bytes()))
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        let hash = digest(&SHA256, bytes);
        let mut hex = String::with_capacity(hash.as_ref().len() * 2);
        for byte in hash.as_ref() {
            let _ = write!(&mut hex, "{byte:02x}");
        }
        hex
    }

    fn legacy_ron08_digest_entry(entry: &McpServerOverride) -> Result<Option<String>, String> {
        let (enabled, agents, disclosure) = match entry {
            McpServerOverride::Define(
                McpServerSpec::Http {
                    auth: McpAuthSpec::None,
                    enabled,
                    agents,
                    disclosure,
                    ..
                }
                | McpServerSpec::Sse {
                    auth: McpAuthSpec::None,
                    enabled,
                    agents,
                    disclosure,
                    ..
                },
            ) => (enabled, agents, disclosure),
            _ => return Ok(None),
        };
        let canonical = ron::to_string(entry).map_err(|error| error.to_string())?;
        let agents_ron = ron::to_string(agents).map_err(|error| error.to_string())?;
        let disclosure_ron = ron::to_string(disclosure).map_err(|error| error.to_string())?;
        let tail = format!(",enabled:{enabled},agents:{agents_ron},disclosure:{disclosure_ron}))");
        let Some(head) = canonical.strip_suffix(&tail) else {
            return Ok(None);
        };
        let Some(prefix) = head.strip_suffix(",auth:r#None") else {
            return Ok(None);
        };
        let legacy = format!("{prefix},auth:None{tail}");
        Ok(Some(Self::sha256_hex(legacy.as_bytes())))
    }

    pub(super) fn evaluate(
        &self,
        repo_root: &Option<String>,
        server_id: &str,
        entry: &McpServerOverride,
    ) -> (bool, Option<String>, Option<String>) {
        let entry_digest = Self::digest_entry(entry).ok();
        let approved = match (repo_root, &entry_digest) {
            (Some(repo), Some(digest)) => {
                self.is_trusted(repo, server_id, digest)
                    || Self::legacy_ron08_digest_entry(entry)
                        .ok()
                        .flatten()
                        .is_some_and(|legacy| self.is_trusted(repo, server_id, &legacy))
            }
            _ => false,
        };
        (approved, entry_digest, repo_root.clone())
    }
}

impl TryFrom<&McpTrustStore> for String {
    type Error = String;

    fn try_from(store: &McpTrustStore) -> Result<Self, Self::Error> {
        let mut store = store.clone();
        store.version = McpConfigFile::VERSION;
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text =
            ron::ser::to_string_pretty(&store, pretty).map_err(|error| error.to_string())?;
        text.push('\n');
        Ok(text)
    }
}
