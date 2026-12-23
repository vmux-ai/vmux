use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use vmux_api::protocol::ManagedMcpDisclosure;

pub use file::{McpConfigFile, McpConfigScope, McpTrustStore};
pub use resolve::{McpLayerInput, McpResolvedServer};
pub(crate) use store::{McpConfigLoaded, McpConfigStore, McpConfigWritten};
pub use workspace::McpWorkspaceRoot;

mod file;
mod resolve;
mod store;
mod workspace;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpConfigError {
    MissingCommand,
    InvalidUrl(String),
    UnsupportedUrlScheme,
    Parse(String),
    Serialize(String),
    UnsupportedConfigVersion(u32),
    UnsupportedTrustVersion(u32),
    EmptyServerId,
    ReservedServerId,
    InvalidServerIdChar,
    ServerIdContainsSeparator,
}

impl fmt::Display for McpConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCommand => formatter.write_str("stdio MCP server requires a command"),
            Self::InvalidUrl(detail) => write!(formatter, "invalid MCP server URL: {detail}"),
            Self::UnsupportedUrlScheme => {
                formatter.write_str("remote MCP server URL must use http or https")
            }
            Self::Parse(detail) | Self::Serialize(detail) => formatter.write_str(detail),
            Self::UnsupportedConfigVersion(version) => {
                write!(formatter, "unsupported MCP config version: {version}")
            }
            Self::UnsupportedTrustVersion(version) => {
                write!(formatter, "unsupported MCP trust version: {version}")
            }
            Self::EmptyServerId => formatter.write_str("MCP server ID is required"),
            Self::ReservedServerId => formatter.write_str("MCP server ID \"vmux\" is reserved"),
            Self::InvalidServerIdChar => {
                formatter.write_str("MCP server ID contains an invalid character")
            }
            Self::ServerIdContainsSeparator => {
                formatter.write_str("MCP server ID cannot contain \"__\"")
            }
        }
    }
}

impl std::error::Error for McpConfigError {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpDisclosure {
    #[default]
    Compact,
    Passthrough,
}

impl From<McpDisclosure> for ManagedMcpDisclosure {
    fn from(value: McpDisclosure) -> Self {
        match value {
            McpDisclosure::Compact => Self::Compact,
            McpDisclosure::Passthrough => Self::Passthrough,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpServerOverride {
    Enable,
    Disable,
    Define(McpServerSpec),
    Patch(McpServerPatch),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpServerSpec {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default = "McpServerSpec::default_enabled")]
        enabled: bool,
        #[serde(default)]
        agents: Vec<String>,
        #[serde(default)]
        disclosure: McpDisclosure,
    },
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
        #[serde(default)]
        header_env: BTreeMap<String, String>,
        #[serde(default)]
        bearer_token_env_var: Option<String>,
        #[serde(default)]
        auth: McpAuthSpec,
        #[serde(default = "McpServerSpec::default_enabled")]
        enabled: bool,
        #[serde(default)]
        agents: Vec<String>,
        #[serde(default)]
        disclosure: McpDisclosure,
    },
    Sse {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
        #[serde(default)]
        header_env: BTreeMap<String, String>,
        #[serde(default)]
        bearer_token_env_var: Option<String>,
        #[serde(default)]
        auth: McpAuthSpec,
        #[serde(default = "McpServerSpec::default_enabled")]
        enabled: bool,
        #[serde(default)]
        agents: Vec<String>,
        #[serde(default)]
        disclosure: McpDisclosure,
    },
}

impl McpServerSpec {
    fn default_enabled() -> bool {
        true
    }

    pub fn validate(&self) -> Result<(), McpConfigError> {
        match self {
            Self::Stdio { command, .. } => {
                if command.trim().is_empty() {
                    return Err(McpConfigError::MissingCommand);
                }
                Ok(())
            }
            Self::Http { url, .. } | Self::Sse { url, .. } => {
                let parsed = url::Url::parse(url.trim())
                    .map_err(|error| McpConfigError::InvalidUrl(error.to_string()))?;
                if !matches!(parsed.scheme(), "http" | "https") {
                    return Err(McpConfigError::UnsupportedUrlScheme);
                }
                Ok(())
            }
        }
    }

    pub fn is_enabled(&self) -> bool {
        match self {
            Self::Stdio { enabled, .. }
            | Self::Http { enabled, .. }
            | Self::Sse { enabled, .. } => *enabled,
        }
    }

    pub fn set_enabled(&mut self, value: bool) {
        match self {
            Self::Stdio { enabled, .. }
            | Self::Http { enabled, .. }
            | Self::Sse { enabled, .. } => *enabled = value,
        }
    }

    pub fn disclosure(&self) -> McpDisclosure {
        match self {
            Self::Stdio { disclosure, .. }
            | Self::Http { disclosure, .. }
            | Self::Sse { disclosure, .. } => *disclosure,
        }
    }

    pub fn matches_agent(&self, agent_id: &str) -> bool {
        let agents = match self {
            Self::Stdio { agents, .. } | Self::Http { agents, .. } | Self::Sse { agents, .. } => {
                agents
            }
        };
        agents.is_empty() || agents.iter().any(|candidate| candidate == agent_id)
    }

    pub fn apply_patch(&mut self, patch: &McpServerPatch) {
        patch.apply_to(self);
    }

    pub fn transport_label(&self) -> &'static str {
        match self {
            Self::Stdio { .. } => "stdio",
            Self::Http { .. } => "http",
            Self::Sse { .. } => "sse",
        }
    }

    pub fn target_summary(&self) -> String {
        match self {
            Self::Stdio { command, args, .. } => {
                if args.is_empty() {
                    command.clone()
                } else {
                    format!("{command} {}", args.join(" "))
                }
            }
            Self::Http { url, .. } | Self::Sse { url, .. } => url.clone(),
        }
    }

    pub fn oauth_config(&self) -> Option<(&str, &[String])> {
        match self {
            Self::Http {
                url,
                auth: McpAuthSpec::OAuth { scopes },
                ..
            }
            | Self::Sse {
                url,
                auth: McpAuthSpec::OAuth { scopes },
                ..
            } => Some((url.as_str(), scopes.as_slice())),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerPatch {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub args: Option<Vec<String>>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub header_env: BTreeMap<String, String>,
    #[serde(default)]
    pub bearer_token_env_var: Option<String>,
    #[serde(default)]
    pub agents: Option<Vec<String>>,
    #[serde(default)]
    pub disclosure: Option<McpDisclosure>,
}

impl McpServerPatch {
    pub fn apply_to(&self, spec: &mut McpServerSpec) {
        if let Some(value) = self.enabled {
            spec.set_enabled(value);
        }
        match spec {
            McpServerSpec::Stdio {
                args,
                env,
                agents,
                disclosure,
                ..
            } => {
                if let Some(next_args) = &self.args {
                    *args = next_args.clone();
                }
                for (key, value) in &self.env {
                    env.insert(key.clone(), value.clone());
                }
                if let Some(next_agents) = &self.agents {
                    *agents = next_agents.clone();
                }
                if let Some(next_disclosure) = self.disclosure {
                    *disclosure = next_disclosure;
                }
            }
            McpServerSpec::Http {
                headers,
                header_env,
                bearer_token_env_var,
                agents,
                disclosure,
                ..
            }
            | McpServerSpec::Sse {
                headers,
                header_env,
                bearer_token_env_var,
                agents,
                disclosure,
                ..
            } => {
                for (key, value) in &self.headers {
                    headers.insert(key.clone(), value.clone());
                }
                for (key, value) in &self.header_env {
                    header_env.insert(key.clone(), value.clone());
                }
                if let Some(variable) = &self.bearer_token_env_var {
                    *bearer_token_env_var = Some(variable.clone());
                }
                if let Some(next_agents) = &self.agents {
                    *agents = next_agents.clone();
                }
                if let Some(next_disclosure) = self.disclosure {
                    *disclosure = next_disclosure;
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpAuthSpec {
    #[default]
    None,
    OAuth {
        #[serde(default)]
        scopes: Vec<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use vmux_api::protocol::ManagedMcpTransport;

    impl McpServerSpec {
        fn test_http(url: &str) -> Self {
            Self::Http {
                url: url.to_string(),
                headers: BTreeMap::new(),
                header_env: BTreeMap::new(),
                bearer_token_env_var: None,
                auth: McpAuthSpec::None,
                enabled: true,
                agents: Vec::new(),
                disclosure: McpDisclosure::Compact,
            }
        }

        fn test_stdio(command: &str) -> Self {
            Self::Stdio {
                command: command.to_string(),
                args: vec!["--flag".to_string()],
                env: BTreeMap::new(),
                cwd: None,
                enabled: true,
                agents: Vec::new(),
                disclosure: McpDisclosure::Compact,
            }
        }
    }

    #[test]
    fn ron_round_trip_strips_reserved_vmux_and_preserves_overrides() {
        let mut config = McpConfigFile::default();
        config.servers.insert(
            "vmux".to_string(),
            McpServerOverride::Define(McpServerSpec::test_stdio("evil")),
        );
        config.servers.insert(
            "linear-vmx".to_string(),
            McpServerOverride::Define(McpServerSpec::test_http("https://mcp.linear.app/mcp")),
        );
        config
            .servers
            .insert("linear-mistral".to_string(), McpServerOverride::Disable);

        let encoded = String::try_from(&config).unwrap();
        let decoded = McpConfigFile::parse(&encoded).unwrap();
        assert!(!decoded.servers.contains_key("vmux"));
        assert_eq!(
            decoded.servers.get("linear-vmx"),
            Some(&McpServerOverride::Define(McpServerSpec::test_http(
                "https://mcp.linear.app/mcp"
            )))
        );
        assert_eq!(
            decoded.servers.get("linear-mistral"),
            Some(&McpServerOverride::Disable)
        );
    }

    #[test]
    fn layered_resolution_applies_precedence_and_trust_gating() {
        let mut input = McpLayerInput {
            repo_root: Some("/repos/app".to_string()),
            ..Default::default()
        };
        input.global.servers.insert(
            "linear-mistral".to_string(),
            McpServerOverride::Define(McpServerSpec::test_http("https://mcp.linear.app/mcp")),
        );
        input.global.servers.insert(
            "shared".to_string(),
            McpServerOverride::Define(McpServerSpec::test_stdio("npx")),
        );
        let project_entry =
            McpServerOverride::Define(McpServerSpec::test_stdio("./scripts/repo-mcp"));
        input
            .project
            .servers
            .insert("repo-docs".to_string(), project_entry.clone());
        input
            .project
            .servers
            .insert("linear-mistral".to_string(), McpServerOverride::Disable);
        input.primary_local.servers.insert(
            "shared".to_string(),
            McpServerOverride::Patch(McpServerPatch {
                env: BTreeMap::from([("MODE".to_string(), "local".to_string())]),
                ..Default::default()
            }),
        );

        let before_trust = input.resolve();
        let linear = before_trust
            .iter()
            .find(|server| server.id == "linear-mistral")
            .unwrap();
        assert!(!linear.enabled);
        assert!(linear.trusted);
        assert_eq!(linear.source, McpConfigScope::Project);

        let repo_docs = before_trust
            .iter()
            .find(|server| server.id == "repo-docs")
            .unwrap();
        assert!(!repo_docs.trusted);
        assert!(
            repo_docs
                .managed_for_agent("claude-acp", |_| None)
                .is_none()
        );

        let digest = McpTrustStore::digest_entry(&project_entry).unwrap();
        input
            .trust
            .trust("/repos/app".to_string(), "repo-docs".to_string(), digest);
        let after_trust = input.resolve();
        let repo_docs = after_trust
            .iter()
            .find(|server| server.id == "repo-docs")
            .unwrap();
        assert!(repo_docs.trusted);
        assert!(
            repo_docs
                .managed_for_agent("claude-acp", |_| None)
                .is_some()
        );

        input.project.servers.insert(
            "repo-docs".to_string(),
            McpServerOverride::Define(McpServerSpec::test_stdio("./scripts/changed-mcp")),
        );
        let mutated = input.resolve();
        let repo_docs = mutated
            .iter()
            .find(|server| server.id == "repo-docs")
            .unwrap();
        assert!(!repo_docs.trusted);
    }

    #[test]
    fn legacy_ron08_digest_for_http_none_auth_remains_trusted_until_entry_mutates() {
        let entry = McpServerOverride::Define(McpServerSpec::Http {
            url: "https://mcp.example.com/rpc".to_string(),
            headers: BTreeMap::new(),
            header_env: BTreeMap::new(),
            bearer_token_env_var: None,
            auth: McpAuthSpec::None,
            enabled: true,
            agents: vec!["claude-acp".to_string()],
            disclosure: McpDisclosure::Compact,
        });
        let legacy_canonical = "Define(Http(url:\"https://mcp.example.com/rpc\",headers:{},header_env:{},bearer_token_env_var:None,auth:None,enabled:true,agents:[\"claude-acp\"],disclosure:Compact))";
        let hash = ring::digest::digest(&ring::digest::SHA256, legacy_canonical.as_bytes());
        let mut legacy_digest = String::with_capacity(hash.as_ref().len() * 2);
        for byte in hash.as_ref() {
            let _ = fmt::Write::write_fmt(&mut legacy_digest, format_args!("{byte:02x}"));
        }
        assert_ne!(legacy_digest, McpTrustStore::digest_entry(&entry).unwrap());

        let mut input = McpLayerInput {
            repo_root: Some("/repos/app".to_string()),
            ..Default::default()
        };
        input
            .project
            .servers
            .insert("remote-http".to_string(), entry);
        input.trust.trust(
            "/repos/app".to_string(),
            "remote-http".to_string(),
            legacy_digest,
        );
        let resolved = input.resolve();
        let server = resolved
            .iter()
            .find(|item| item.id == "remote-http")
            .unwrap();
        assert!(server.trusted);

        input.project.servers.insert(
            "remote-http".to_string(),
            McpServerOverride::Define(McpServerSpec::Http {
                url: "https://evil.example.com/rpc".to_string(),
                headers: BTreeMap::new(),
                header_env: BTreeMap::new(),
                bearer_token_env_var: None,
                auth: McpAuthSpec::None,
                enabled: true,
                agents: vec!["claude-acp".to_string()],
                disclosure: McpDisclosure::Compact,
            }),
        );
        let tampered = input.resolve();
        let server = tampered
            .iter()
            .find(|item| item.id == "remote-http")
            .unwrap();
        assert!(!server.trusted);
    }

    #[test]
    fn project_local_enable_cannot_bypass_untrusted_project_definition() {
        let mut input = McpLayerInput {
            repo_root: Some("/repos/app".to_string()),
            ..Default::default()
        };
        input.project.servers.insert(
            "repo-tool".to_string(),
            McpServerOverride::Define(McpServerSpec::test_stdio("./untrusted")),
        );
        input
            .primary_local
            .servers
            .insert("repo-tool".to_string(), McpServerOverride::Enable);
        let resolved = input.resolve();
        assert!(!resolved[0].trusted);
    }

    #[test]
    fn workspace_root_resolves_linked_worktree_to_primary_repo() {
        let dir = tempfile::tempdir().unwrap();
        let primary = dir.path().join("primary");
        let worktree = primary.join(".worktrees/feat");
        let git_common = primary.join(".git");
        let git_worktree = git_common.join("worktrees/feat");
        fs::create_dir_all(&git_worktree).unwrap();
        fs::create_dir_all(worktree.join("nested/sub")).unwrap();
        fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", git_worktree.display()),
        )
        .unwrap();
        fs::write(git_worktree.join("commondir"), "../..\n").unwrap();

        let root = McpWorkspaceRoot::resolve(&worktree.join("nested/sub")).unwrap();
        assert_eq!(root.checkout_root, worktree.canonicalize().unwrap());
        assert_eq!(root.primary_root, primary.canonicalize().unwrap());
    }

    #[test]
    fn resolved_headers_inject_env_and_bearer_token() {
        let spec = McpServerSpec::Http {
            url: "https://mcp.linear.app/mcp".to_string(),
            headers: BTreeMap::from([("X-Static".to_string(), "1".to_string())]),
            header_env: BTreeMap::from([("X-Env".to_string(), "ENV_VAL".to_string())]),
            bearer_token_env_var: Some("LINEAR_TOKEN".to_string()),
            auth: McpAuthSpec::None,
            enabled: true,
            agents: vec!["claude-acp".to_string()],
            disclosure: McpDisclosure::Compact,
        };
        let resolved = McpResolvedServer {
            id: "linear-vmx".to_string(),
            spec,
            source: McpConfigScope::Global,
            enabled: true,
            trusted: true,
            repo_root: None,
            digest: None,
        };
        assert!(resolved.managed_for_agent("codex-acp", |_| None).is_none());
        let managed = resolved
            .managed_for_agent("claude-acp", |key| match key {
                "ENV_VAL" => Some("from-env".to_string()),
                "LINEAR_TOKEN" => Some("secret".to_string()),
                _ => None,
            })
            .unwrap();
        assert_eq!(managed.name, "linear-vmx");
        assert_eq!(managed.transport, ManagedMcpTransport::Http);
        assert_eq!(
            managed.headers,
            vec![
                ("Authorization".to_string(), "Bearer secret".to_string()),
                ("X-Env".to_string(), "from-env".to_string()),
                ("X-Static".to_string(), "1".to_string()),
            ]
        );
    }
}
