use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

use serde::{Deserialize, Serialize};
use vmux_api::protocol::ManagedMcpDisclosure;

pub use file::{ConfigFile, ConfigScope, TrustStore};
#[cfg(test)]
pub(crate) use resolve::ManagedServer;
pub(crate) use resolve::ManagedServers;
pub use resolve::{LayerInput, ResolvedServer};
pub(crate) use store::{McpConfigLoaded, McpConfigStore, McpConfigWritten};
pub(crate) use workspace::ResolvedWorkspaceRoot;
pub use workspace::WorkspaceRoot;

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

impl Error for McpConfigError {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Disclosure {
    #[default]
    Compact,
    Passthrough,
}

impl From<Disclosure> for ManagedMcpDisclosure {
    fn from(value: Disclosure) -> Self {
        match value {
            Disclosure::Compact => Self::Compact,
            Disclosure::Passthrough => Self::Passthrough,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerOverride {
    Enable,
    Disable,
    Define(ServerSpec),
    Patch(ServerPatch),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerSpec {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default = "ServerSpec::default_enabled")]
        enabled: bool,
        #[serde(default)]
        agents: Vec<String>,
        #[serde(default)]
        disclosure: Disclosure,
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
        auth: AuthSpec,
        #[serde(default = "ServerSpec::default_enabled")]
        enabled: bool,
        #[serde(default)]
        agents: Vec<String>,
        #[serde(default)]
        disclosure: Disclosure,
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
        auth: AuthSpec,
        #[serde(default = "ServerSpec::default_enabled")]
        enabled: bool,
        #[serde(default)]
        agents: Vec<String>,
        #[serde(default)]
        disclosure: Disclosure,
    },
}

impl ServerSpec {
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

    pub fn matches_agent(&self, agent_id: &str) -> bool {
        let agents = match self {
            Self::Stdio { agents, .. } | Self::Http { agents, .. } | Self::Sse { agents, .. } => {
                agents
            }
        };
        agents.is_empty() || agents.iter().any(|candidate| candidate == agent_id)
    }

    pub fn apply_patch(&mut self, patch: &ServerPatch) {
        let _ = ServerPatchApplied::from((self, patch));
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
                auth: AuthSpec::OAuth { scopes },
                ..
            }
            | Self::Sse {
                url,
                auth: AuthSpec::OAuth { scopes },
                ..
            } => Some((url.as_str(), scopes.as_slice())),
            _ => None,
        }
    }
}

impl From<&ServerSpec> for Disclosure {
    fn from(spec: &ServerSpec) -> Self {
        match spec {
            ServerSpec::Stdio { disclosure, .. }
            | ServerSpec::Http { disclosure, .. }
            | ServerSpec::Sse { disclosure, .. } => *disclosure,
        }
    }
}

struct ServerPatchApplied;

impl From<(&mut ServerSpec, &ServerPatch)> for ServerPatchApplied {
    fn from((spec, patch): (&mut ServerSpec, &ServerPatch)) -> Self {
        if let Some(value) = patch.enabled {
            spec.set_enabled(value);
        }
        match spec {
            ServerSpec::Stdio {
                args,
                env,
                agents,
                disclosure,
                ..
            } => {
                if let Some(next_args) = &patch.args {
                    *args = next_args.clone();
                }
                for (key, value) in &patch.env {
                    env.insert(key.clone(), value.clone());
                }
                if let Some(next_agents) = &patch.agents {
                    *agents = next_agents.clone();
                }
                if let Some(next_disclosure) = patch.disclosure {
                    *disclosure = next_disclosure;
                }
            }
            ServerSpec::Http {
                headers,
                header_env,
                bearer_token_env_var,
                agents,
                disclosure,
                ..
            }
            | ServerSpec::Sse {
                headers,
                header_env,
                bearer_token_env_var,
                agents,
                disclosure,
                ..
            } => {
                for (key, value) in &patch.headers {
                    headers.insert(key.clone(), value.clone());
                }
                for (key, value) in &patch.header_env {
                    header_env.insert(key.clone(), value.clone());
                }
                if let Some(variable) = &patch.bearer_token_env_var {
                    *bearer_token_env_var = Some(variable.clone());
                }
                if let Some(next_agents) = &patch.agents {
                    *agents = next_agents.clone();
                }
                if let Some(next_disclosure) = patch.disclosure {
                    *disclosure = next_disclosure;
                }
            }
        }
        Self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerPatch {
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
    pub disclosure: Option<Disclosure>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthSpec {
    #[default]
    None,
    OAuth {
        #[serde(default)]
        scopes: Vec<String>,
    },
}

#[cfg(test)]
mod tests {
    use std::fs;

    use ring::digest::{SHA256, digest};
    use vmux_api::protocol::ManagedMcpTransport;

    use super::*;

    impl ServerSpec {
        fn test_http(url: &str) -> Self {
            Self::Http {
                url: url.to_string(),
                headers: BTreeMap::new(),
                header_env: BTreeMap::new(),
                bearer_token_env_var: None,
                auth: AuthSpec::None,
                enabled: true,
                agents: Vec::new(),
                disclosure: Disclosure::Compact,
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
                disclosure: Disclosure::Compact,
            }
        }
    }

    #[test]
    fn ron_round_trip_strips_reserved_vmux_and_preserves_overrides() {
        let mut config = ConfigFile::default();
        config.servers.insert(
            "vmux".to_string(),
            ServerOverride::Define(ServerSpec::test_stdio("evil")),
        );
        config.servers.insert(
            "linear-vmx".to_string(),
            ServerOverride::Define(ServerSpec::test_http("https://mcp.linear.app/mcp")),
        );
        config
            .servers
            .insert("linear-mistral".to_string(), ServerOverride::Disable);

        let encoded = String::try_from(&config).unwrap();
        let decoded = ConfigFile::parse(&encoded).unwrap();
        assert!(!decoded.servers.contains_key("vmux"));
        assert_eq!(
            decoded.servers.get("linear-vmx"),
            Some(&ServerOverride::Define(ServerSpec::test_http(
                "https://mcp.linear.app/mcp"
            )))
        );
        assert_eq!(
            decoded.servers.get("linear-mistral"),
            Some(&ServerOverride::Disable)
        );
    }

    #[test]
    fn layered_resolution_applies_precedence_and_trust_gating() {
        let mut input = LayerInput {
            repo_root: Some("/repos/app".to_string()),
            ..Default::default()
        };
        input.global.servers.insert(
            "linear-mistral".to_string(),
            ServerOverride::Define(ServerSpec::test_http("https://mcp.linear.app/mcp")),
        );
        input.global.servers.insert(
            "shared".to_string(),
            ServerOverride::Define(ServerSpec::test_stdio("npx")),
        );
        let project_entry = ServerOverride::Define(ServerSpec::test_stdio("./scripts/repo-mcp"));
        input
            .project
            .servers
            .insert("repo-docs".to_string(), project_entry.clone());
        input
            .project
            .servers
            .insert("linear-mistral".to_string(), ServerOverride::Disable);
        input.primary_local.servers.insert(
            "shared".to_string(),
            ServerOverride::Patch(ServerPatch {
                env: BTreeMap::from([("MODE".to_string(), "local".to_string())]),
                ..Default::default()
            }),
        );

        let before_trust = Vec::<ResolvedServer>::from(&input);
        let linear = before_trust
            .iter()
            .find(|server| server.id == "linear-mistral")
            .unwrap();
        assert!(!linear.enabled);
        assert!(linear.trusted);
        assert_eq!(linear.source, ConfigScope::Project);

        let repo_docs = before_trust
            .iter()
            .find(|server| server.id == "repo-docs")
            .unwrap();
        assert!(!repo_docs.trusted);
        assert!(
            ManagedServer::from((repo_docs, "claude-acp", |_: &str| None))
                .0
                .is_none()
        );

        let digest = TrustStore::digest_entry(&project_entry).unwrap();
        input
            .trust
            .trust("/repos/app".to_string(), "repo-docs".to_string(), digest);
        let after_trust = Vec::<ResolvedServer>::from(&input);
        let repo_docs = after_trust
            .iter()
            .find(|server| server.id == "repo-docs")
            .unwrap();
        assert!(repo_docs.trusted);
        assert!(
            ManagedServer::from((repo_docs, "claude-acp", |_: &str| None))
                .0
                .is_some()
        );

        input.project.servers.insert(
            "repo-docs".to_string(),
            ServerOverride::Define(ServerSpec::test_stdio("./scripts/changed-mcp")),
        );
        let mutated = Vec::<ResolvedServer>::from(&input);
        let repo_docs = mutated
            .iter()
            .find(|server| server.id == "repo-docs")
            .unwrap();
        assert!(!repo_docs.trusted);
    }

    #[test]
    fn legacy_ron08_digest_for_http_none_auth_remains_trusted_until_entry_mutates() {
        let entry = ServerOverride::Define(ServerSpec::Http {
            url: "https://mcp.example.com/rpc".to_string(),
            headers: BTreeMap::new(),
            header_env: BTreeMap::new(),
            bearer_token_env_var: None,
            auth: AuthSpec::None,
            enabled: true,
            agents: vec!["claude-acp".to_string()],
            disclosure: Disclosure::Compact,
        });
        let legacy_canonical = "Define(Http(url:\"https://mcp.example.com/rpc\",headers:{},header_env:{},bearer_token_env_var:None,auth:None,enabled:true,agents:[\"claude-acp\"],disclosure:Compact))";
        let hash = digest(&SHA256, legacy_canonical.as_bytes());
        let mut legacy_digest = String::with_capacity(hash.as_ref().len() * 2);
        for byte in hash.as_ref() {
            let _ = fmt::Write::write_fmt(&mut legacy_digest, format_args!("{byte:02x}"));
        }
        assert_ne!(legacy_digest, TrustStore::digest_entry(&entry).unwrap());

        let mut input = LayerInput {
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
        let resolved = Vec::<ResolvedServer>::from(&input);
        let server = resolved
            .iter()
            .find(|item| item.id == "remote-http")
            .unwrap();
        assert!(server.trusted);

        input.project.servers.insert(
            "remote-http".to_string(),
            ServerOverride::Define(ServerSpec::Http {
                url: "https://evil.example.com/rpc".to_string(),
                headers: BTreeMap::new(),
                header_env: BTreeMap::new(),
                bearer_token_env_var: None,
                auth: AuthSpec::None,
                enabled: true,
                agents: vec!["claude-acp".to_string()],
                disclosure: Disclosure::Compact,
            }),
        );
        let tampered = Vec::<ResolvedServer>::from(&input);
        let server = tampered
            .iter()
            .find(|item| item.id == "remote-http")
            .unwrap();
        assert!(!server.trusted);
    }

    #[test]
    fn project_local_enable_cannot_bypass_untrusted_project_definition() {
        let mut input = LayerInput {
            repo_root: Some("/repos/app".to_string()),
            ..Default::default()
        };
        input.project.servers.insert(
            "repo-tool".to_string(),
            ServerOverride::Define(ServerSpec::test_stdio("./untrusted")),
        );
        input
            .primary_local
            .servers
            .insert("repo-tool".to_string(), ServerOverride::Enable);
        let resolved = Vec::<ResolvedServer>::from(&input);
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

        let root = ResolvedWorkspaceRoot::from(worktree.join("nested/sub").as_path())
            .0
            .unwrap();
        assert_eq!(root.checkout_root, worktree.canonicalize().unwrap());
        assert_eq!(root.primary_root, primary.canonicalize().unwrap());
    }

    #[test]
    fn resolved_headers_inject_env_and_bearer_token() {
        let spec = ServerSpec::Http {
            url: "https://mcp.linear.app/mcp".to_string(),
            headers: BTreeMap::from([("X-Static".to_string(), "1".to_string())]),
            header_env: BTreeMap::from([("X-Env".to_string(), "ENV_VAL".to_string())]),
            bearer_token_env_var: Some("LINEAR_TOKEN".to_string()),
            auth: AuthSpec::None,
            enabled: true,
            agents: vec!["claude-acp".to_string()],
            disclosure: Disclosure::Compact,
        };
        let resolved = ResolvedServer {
            id: "linear-vmx".to_string(),
            spec,
            source: ConfigScope::Global,
            enabled: true,
            trusted: true,
            repo_root: None,
            digest: None,
        };
        assert!(
            ManagedServer::from((&resolved, "codex-acp", |_: &str| None))
                .0
                .is_none()
        );
        let managed = ManagedServer::from((&resolved, "claude-acp", |key: &str| match key {
            "ENV_VAL" => Some("from-env".to_string()),
            "LINEAR_TOKEN" => Some("secret".to_string()),
            _ => None,
        }))
        .0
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
