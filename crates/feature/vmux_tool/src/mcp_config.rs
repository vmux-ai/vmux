use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use vmux_api::protocol::{ManagedMcpServer, ManagedMcpTransport};

pub use crate::driver::workspace::McpWorkspaceRoot;
use crate::{McpServerManifest, McpTransport};
pub use file::{McpConfigFile, McpConfigScope, McpTrustStore};
pub use resolve::{McpLayerInput, McpResolvedServer};

mod file;
mod resolve;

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
    },
}

impl McpServerSpec {
    fn default_enabled() -> bool {
        true
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Stdio { command, .. } => {
                if command.trim().is_empty() {
                    return Err("stdio MCP server requires a command".to_string());
                }
                Ok(())
            }
            Self::Http { url, .. } | Self::Sse { url, .. } => {
                let parsed = url::Url::parse(url.trim())
                    .map_err(|error| format!("invalid MCP server URL: {error}"))?;
                if !matches!(parsed.scheme(), "http" | "https") {
                    return Err("remote MCP server URL must use http or https".to_string());
                }
                Ok(())
            }
        }
    }

    pub fn from_legacy(manifest: &McpServerManifest) -> Option<Self> {
        match manifest.transport {
            McpTransport::Stdio => Some(Self::Stdio {
                command: manifest.command.clone()?,
                args: manifest.args.clone(),
                env: manifest.env.clone(),
                cwd: manifest.cwd.clone(),
                enabled: true,
                agents: Vec::new(),
            }),
            McpTransport::Http => Some(Self::Http {
                url: manifest.url.clone()?,
                headers: manifest.headers.clone(),
                header_env: manifest.header_env.clone(),
                bearer_token_env_var: manifest.bearer_token_env_var.clone(),
                auth: McpAuthSpec::None,
                enabled: true,
                agents: Vec::new(),
            }),
            McpTransport::Sse => Some(Self::Sse {
                url: manifest.url.clone()?,
                headers: manifest.headers.clone(),
                header_env: manifest.header_env.clone(),
                bearer_token_env_var: manifest.bearer_token_env_var.clone(),
                auth: McpAuthSpec::None,
                enabled: true,
                agents: Vec::new(),
            }),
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

    pub fn apply_patch(&mut self, patch: &McpServerPatch) {
        if let Some(value) = patch.enabled {
            self.set_enabled(value);
        }
        match self {
            Self::Stdio {
                args, env, agents, ..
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
            }
            Self::Http {
                headers,
                header_env,
                bearer_token_env_var,
                agents,
                ..
            }
            | Self::Sse {
                headers,
                header_env,
                bearer_token_env_var,
                agents,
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
            }
        }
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

    pub fn to_managed(
        &self,
        name: &str,
        env_lookup: impl Fn(&str) -> Option<String>,
    ) -> ManagedMcpServer {
        match self {
            Self::Stdio {
                command,
                args,
                env,
                cwd,
                ..
            } => ManagedMcpServer {
                name: name.to_string(),
                transport: ManagedMcpTransport::Stdio,
                command: Some(command.clone()),
                args: args.clone(),
                env: env
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
                cwd: cwd.clone(),
                url: None,
                headers: Vec::new(),
                oauth: false,
            },
            Self::Http {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            } => ManagedMcpServer {
                name: name.to_string(),
                transport: ManagedMcpTransport::Http,
                command: None,
                args: Vec::new(),
                env: Vec::new(),
                cwd: None,
                url: Some(url.clone()),
                headers: Self::resolve_headers(
                    headers,
                    header_env,
                    bearer_token_env_var.as_deref(),
                    env_lookup,
                ),
                oauth: matches!(auth, McpAuthSpec::OAuth { .. }),
            },
            Self::Sse {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            } => ManagedMcpServer {
                name: name.to_string(),
                transport: ManagedMcpTransport::Sse,
                command: None,
                args: Vec::new(),
                env: Vec::new(),
                cwd: None,
                url: Some(url.clone()),
                headers: Self::resolve_headers(
                    headers,
                    header_env,
                    bearer_token_env_var.as_deref(),
                    env_lookup,
                ),
                oauth: matches!(auth, McpAuthSpec::OAuth { .. }),
            },
        }
    }

    fn resolve_headers(
        headers: &BTreeMap<String, String>,
        header_env: &BTreeMap<String, String>,
        bearer_token_env_var: Option<&str>,
        env_lookup: impl Fn(&str) -> Option<String>,
    ) -> Vec<(String, String)> {
        let mut resolved = headers.clone();
        for (header, variable) in header_env {
            if let Some(value) = env_lookup(variable) {
                resolved.insert(header.clone(), value);
            }
        }
        if let Some(variable) = bearer_token_env_var
            && let Some(value) = env_lookup(variable)
        {
            resolved.insert("Authorization".to_string(), format!("Bearer {value}"));
        }
        resolved.into_iter().collect()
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

        let encoded = config.encode().unwrap();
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
                .to_managed_for_agent("claude-acp", |_| None)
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
                .to_managed_for_agent("claude-acp", |_| None)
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
        assert!(
            resolved
                .to_managed_for_agent("codex-acp", |_| None)
                .is_none()
        );
        let managed = resolved
            .to_managed_for_agent("claude-acp", |key| match key {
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
