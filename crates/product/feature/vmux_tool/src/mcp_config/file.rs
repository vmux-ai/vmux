use std::collections::BTreeMap;
use std::fmt::Write;

use bevy_ecs::prelude::Component;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};

use super::{McpAuthSpec, McpDisclosure, McpServerOverride, McpServerSpec};
use crate::{McpManifest, McpServerManifest, McpTransport};

impl McpServerSpec {
    pub fn from_legacy(manifest: &McpServerManifest) -> Option<Self> {
        match manifest.transport {
            McpTransport::Stdio => Some(Self::Stdio {
                command: manifest.command.clone()?,
                args: manifest.args.clone(),
                env: manifest.env.clone(),
                cwd: manifest.cwd.clone(),
                enabled: true,
                agents: Vec::new(),
                disclosure: McpDisclosure::Compact,
            }),
            McpTransport::Http => Some(Self::Http {
                url: manifest.url.clone()?,
                headers: manifest.headers.clone(),
                header_env: manifest.header_env.clone(),
                bearer_token_env_var: manifest.bearer_token_env_var.clone(),
                auth: McpAuthSpec::None,
                enabled: true,
                agents: Vec::new(),
                disclosure: McpDisclosure::Compact,
            }),
            McpTransport::Sse => Some(Self::Sse {
                url: manifest.url.clone()?,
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

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpConfigFile {
    #[serde(default = "McpConfigFileOps::default_version")]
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

    pub fn parse(source: &str) -> Result<Self, String> {
        let mut config: Self = ron::from_str(source).map_err(|error| error.to_string())?;
        if config.version != Self::VERSION {
            return Err(format!(
                "unsupported MCP config version: {}",
                config.version
            ));
        }
        McpConfigFileMut(&mut config).normalize();
        Ok(config)
    }

    pub fn from_legacy(manifest: &McpManifest) -> Self {
        let mut servers = BTreeMap::new();
        for (id, server) in &manifest.servers {
            if id == "vmux" || id.trim().is_empty() {
                continue;
            }
            let legacy: &McpServerManifest = server;
            if let Some(spec) = McpServerSpec::from_legacy(legacy) {
                servers.insert(id.clone(), McpServerOverride::Define(spec));
            }
        }
        Self {
            version: Self::VERSION,
            servers,
        }
    }
}

#[derive(Clone, Copy)]
pub struct McpConfigFileOps<'a>(pub &'a McpConfigFile);

impl McpConfigFileOps<'_> {
    fn default_version() -> u32 {
        McpConfigFile::VERSION
    }

    pub fn encode(self) -> Result<String, String> {
        let mut config = self.0.clone();
        config.version = McpConfigFile::VERSION;
        McpConfigFileMut(&mut config).normalize();
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text =
            ron::ser::to_string_pretty(&config, pretty).map_err(|error| error.to_string())?;
        text.push('\n');
        Ok(text)
    }

    pub fn validate_server_id(id: &str) -> Result<String, String> {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return Err("MCP server ID is required".to_string());
        }
        if trimmed == "vmux" {
            return Err("MCP server ID \"vmux\" is reserved".to_string());
        }
        if trimmed.contains('\0') {
            return Err("MCP server ID contains an invalid character".to_string());
        }
        if trimmed.contains("__") {
            return Err("MCP server ID cannot contain \"__\"".to_string());
        }
        Ok(trimmed.to_string())
    }
}

pub struct McpConfigFileMut<'a>(pub &'a mut McpConfigFile);

impl McpConfigFileMut<'_> {
    pub fn normalize(self) {
        self.0
            .servers
            .retain(|id, _| id == id.trim() && McpConfigFileOps::validate_server_id(id).is_ok());
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpConfigScope {
    LegacyTools,
    #[default]
    Global,
    Profile,
    Project,
    ProjectLocal,
}

impl McpConfigScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::LegacyTools => "legacy tools.toml",
            Self::Global => "global · mcp.ron",
            Self::Profile => "profile · mcp.ron",
            Self::Project => "project · .vmux/mcp.ron",
            Self::ProjectLocal => "local · .vmux/mcp.local.ron",
        }
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpTrustStore {
    #[serde(default = "McpConfigFileOps::default_version")]
    pub version: u32,
    #[serde(default)]
    pub repositories: BTreeMap<String, BTreeMap<String, String>>,
}

impl McpTrustStore {
    pub fn parse(source: &str) -> Result<Self, String> {
        let store: Self = ron::from_str(source).map_err(|error| error.to_string())?;
        if store.version != McpConfigFile::VERSION {
            return Err(format!("unsupported MCP trust version: {}", store.version));
        }
        Ok(store)
    }
}

#[derive(Clone, Copy)]
pub struct McpTrustStoreOps<'a>(pub &'a McpTrustStore);

impl McpTrustStoreOps<'_> {
    pub fn encode(self) -> Result<String, String> {
        let mut store = self.0.clone();
        store.version = McpConfigFile::VERSION;
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text =
            ron::ser::to_string_pretty(&store, pretty).map_err(|error| error.to_string())?;
        text.push('\n');
        Ok(text)
    }

    pub fn is_trusted(self, repo_root: &str, server_id: &str, expected: &str) -> bool {
        self.0
            .repositories
            .get(repo_root)
            .and_then(|servers| servers.get(server_id))
            .is_some_and(|saved| saved == expected)
    }

    pub fn digest_entry(entry: &McpServerOverride) -> Result<String, String> {
        let canonical = ron::to_string(entry).map_err(|error| error.to_string())?;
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
        self,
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

pub struct McpTrustStoreMut<'a>(pub &'a mut McpTrustStore);

impl McpTrustStoreMut<'_> {
    pub fn trust(self, repo_root: String, server_id: String, entry_digest: String) {
        self.0
            .repositories
            .entry(repo_root)
            .or_default()
            .insert(server_id, entry_digest);
    }
}
