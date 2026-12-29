use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use vmux_tool::io::LocalFs;

use crate::mcp_config::{AuthSpec, ResolvedServer, ServerSpec};
use crate::mcp_oauth::{OauthFlow, OauthStatus};
use crate::{ConfigDocument, ServerManifest};

pub struct Doctor {
    home: PathBuf,
}

impl From<&Doctor> for BTreeMap<String, Vec<String>> {
    fn from(doctor: &Doctor) -> Self {
        let mut found = BTreeMap::<String, Vec<String>>::new();
        for relative in [
            ".claude.json",
            ".codex/config.toml",
            ".vibe/config.toml",
            ".gemini/settings.json",
            ".mcp.json",
        ] {
            let path = doctor.home.join(relative);
            let Ok(source) = LocalFs(&path).read_to_string() else {
                continue;
            };
            let Ok(document) = ConfigDocument::try_from(source.as_str()) else {
                continue;
            };
            let Ok(entries) = Vec::<(String, Value)>::try_from(&document) else {
                continue;
            };
            for (name, value) in entries {
                if name == "vmux" || ServerManifest::try_from(&value).is_err() {
                    continue;
                }
                found
                    .entry(name)
                    .or_default()
                    .push(path.to_string_lossy().into_owned());
            }
        }
        found
    }
}

impl Doctor {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }

    pub fn report(
        &self,
        servers: &[ResolvedServer],
        diagnostics: &[String],
        oauth: Option<&OauthFlow>,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        for warning in diagnostics {
            lines.push(format!("error: {warning}"));
        }
        let external = BTreeMap::<String, Vec<String>>::from(self);
        if servers.is_empty() {
            lines.push("no Vmux-managed MCP servers configured".to_string());
        }
        for server in servers {
            let mut notes = vec![
                server.spec.transport_label().to_string(),
                server.source.label().to_string(),
            ];
            if !server.trusted {
                notes.push(format!(
                    "untrusted (run `vmux tools mcp trust {}`)",
                    server.id
                ));
            } else if !server.enabled {
                notes.push("disabled".to_string());
            } else {
                notes.push("enabled".to_string());
            }
            if let Some((url, _)) = server.spec.oauth_config() {
                let status = oauth
                    .map(|flow| OauthStatus::from((flow, server.id.as_str(), url)))
                    .unwrap_or(OauthStatus::Unreadable);
                notes.push(<&str>::from(status).to_string());
            }
            if let Some(paths) = external.get(&server.id) {
                notes.push(format!("duplicated in {}", paths.join(", ")));
            }
            lines.push(format!("{} · {}", server.id, notes.join(" · ")));
        }
        for (name, paths) in &external {
            if servers.iter().any(|server| &server.id == name) {
                continue;
            }
            if paths.len() > 1 {
                lines.push(format!(
                    "external {name} · configured in multiple agent files: {}",
                    paths.join(", ")
                ));
            }
        }
        lines
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpSyncError {
    UnsupportedTarget(String),
    ParseConfig(String),
    InvalidConfigRoot(&'static str),
    InvalidServersSection(&'static str),
    SerializeConfig(String),
}

impl fmt::Display for McpSyncError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedTarget(target) => write!(
                formatter,
                "unsupported sync target \"{target}\" (expected claude, codex, gemini, or vibe)"
            ),
            Self::ParseConfig(detail) | Self::SerializeConfig(detail) => {
                formatter.write_str(detail)
            }
            Self::InvalidConfigRoot(detail) | Self::InvalidServersSection(detail) => {
                formatter.write_str(detail)
            }
        }
    }
}

impl Error for McpSyncError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncAgent {
    Claude,
    Codex,
    Gemini,
    Vibe,
}

impl TryFrom<&str> for SyncAgent {
    type Error = McpSyncError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-acp" => Ok(Self::Claude),
            "codex" | "codex-acp" => Ok(Self::Codex),
            "gemini" => Ok(Self::Gemini),
            "vibe" | "mistral-vibe" => Ok(Self::Vibe),
            other => Err(McpSyncError::UnsupportedTarget(other.to_string())),
        }
    }
}

impl From<SyncAgent> for &'static str {
    fn from(agent: SyncAgent) -> Self {
        match agent {
            SyncAgent::Claude => "claude-acp",
            SyncAgent::Codex => "codex-acp",
            SyncAgent::Gemini => "gemini",
            SyncAgent::Vibe => "mistral-vibe",
        }
    }
}

impl SyncAgent {
    pub fn config_path(self, home: &Path) -> PathBuf {
        match self {
            Self::Claude => home.join(".claude.json"),
            Self::Codex => home.join(".codex").join("config.toml"),
            Self::Gemini => home.join(".gemini").join("settings.json"),
            Self::Vibe => home.join(".vibe").join("config.toml"),
        }
    }
}

#[derive(Clone)]
pub struct Sync {
    agent: SyncAgent,
    proxy_binary: String,
    profile_name: String,
    cwd: Option<PathBuf>,
}

struct SyncProxyArgs(Vec<String>);

impl From<(&Sync, &str)> for SyncProxyArgs {
    fn from((sync, server_id): (&Sync, &str)) -> Self {
        let mut args = vec![
            "mcp-proxy".to_string(),
            "--server".to_string(),
            server_id.to_string(),
            "--profile".to_string(),
            sync.profile_name.clone(),
        ];
        if let Some(cwd) = &sync.cwd {
            args.push("--cwd".to_string());
            args.push(cwd.to_string_lossy().into_owned());
        }
        Self(args)
    }
}

struct SyncNeedsProxy(bool);

impl From<(&Sync, &ServerSpec)> for SyncNeedsProxy {
    fn from((sync, spec): (&Sync, &ServerSpec)) -> Self {
        let vibe = sync.agent == SyncAgent::Vibe;
        let needs = match spec {
            ServerSpec::Stdio { cwd, env, .. } => cwd.is_some() || (vibe && !env.is_empty()),
            ServerSpec::Http {
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            }
            | ServerSpec::Sse {
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            } => {
                let sse = matches!(spec, ServerSpec::Sse { .. });
                (sse && sync.agent == SyncAgent::Codex)
                    || matches!(auth, AuthSpec::OAuth { .. })
                    || !header_env.is_empty()
                    || (bearer_token_env_var.is_some() && (sse || sync.agent != SyncAgent::Codex))
                    || (vibe && !headers.is_empty())
            }
        };
        Self(needs)
    }
}

impl Sync {
    pub fn new(
        agent: SyncAgent,
        proxy_binary: impl Into<String>,
        profile_name: impl Into<String>,
        cwd: Option<PathBuf>,
    ) -> Self {
        Self {
            agent,
            proxy_binary: proxy_binary.into(),
            profile_name: profile_name.into(),
            cwd,
        }
    }

    pub fn render(
        &self,
        existing: Option<&str>,
        servers: &[ResolvedServer],
    ) -> Result<String, McpSyncError> {
        let agent_id = <&str>::from(self.agent);
        let active: Vec<&ResolvedServer> = servers
            .iter()
            .filter(|server| {
                server.enabled && server.trusted && server.spec.matches_agent(agent_id)
            })
            .collect();
        let render = |output: Result<SyncRenderOutput, McpSyncError>| output.map(|out| out.0);
        match self.agent {
            SyncAgent::Claude | SyncAgent::Gemini => render(SyncRenderOutput::try_from((
                &JsonSyncRenderer(self.clone()),
                existing,
                active.as_slice(),
            ))),
            SyncAgent::Codex => render(SyncRenderOutput::try_from((
                &CodexSyncRenderer(self.clone()),
                existing,
                active.as_slice(),
            ))),
            SyncAgent::Vibe => render(SyncRenderOutput::try_from((
                &VibeSyncRenderer(self.clone()),
                existing,
                active.as_slice(),
            ))),
        }
    }
}

struct SyncRenderOutput(String);

struct JsonSyncRenderer(Sync);

impl TryFrom<(&JsonSyncRenderer, Option<&str>, &[&ResolvedServer])> for SyncRenderOutput {
    type Error = McpSyncError;

    fn try_from(
        (renderer, existing, servers): (&JsonSyncRenderer, Option<&str>, &[&ResolvedServer]),
    ) -> Result<Self, Self::Error> {
        let mut root: Value = match existing.filter(|text| !text.trim().is_empty()) {
            Some(text) => serde_json::from_str(text)
                .map_err(|error| McpSyncError::ParseConfig(error.to_string()))?,
            None => json!({}),
        };
        let object = root.as_object_mut().ok_or(McpSyncError::InvalidConfigRoot(
            "MCP JSON config root must be an object",
        ))?;
        let mcp_servers = object
            .entry("mcpServers")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or(McpSyncError::InvalidServersSection(
                "mcpServers must be an object",
            ))?;
        for server in servers {
            let entry = if SyncNeedsProxy::from((&renderer.0, &server.spec)).0 {
                json!({
                    "command": renderer.0.proxy_binary,
                    "args": SyncProxyArgs::from((&renderer.0, server.id.as_str())).0,
                })
            } else {
                match &server.spec {
                    ServerSpec::Stdio {
                        command, args, env, ..
                    } => {
                        let mut map = Map::new();
                        map.insert("command".into(), Value::String(command.clone()));
                        if !args.is_empty() {
                            map.insert("args".into(), json!(args));
                        }
                        if !env.is_empty() {
                            map.insert("env".into(), json!(env));
                        }
                        Value::Object(map)
                    }
                    ServerSpec::Http { url, headers, .. }
                    | ServerSpec::Sse { url, headers, .. } => {
                        let kind = if matches!(server.spec, ServerSpec::Http { .. }) {
                            "http"
                        } else {
                            "sse"
                        };
                        let mut map = Map::new();
                        map.insert("type".into(), Value::String(kind.into()));
                        map.insert("url".into(), Value::String(url.clone()));
                        if !headers.is_empty() {
                            map.insert("headers".into(), json!(headers));
                        }
                        Value::Object(map)
                    }
                }
            };
            mcp_servers.insert(server.id.clone(), entry);
        }
        let mut text = serde_json::to_string_pretty(&root)
            .map_err(|error| McpSyncError::SerializeConfig(error.to_string()))?;
        text.push('\n');
        Ok(Self(text))
    }
}

struct CodexSyncRenderer(Sync);

impl TryFrom<(&CodexSyncRenderer, Option<&str>, &[&ResolvedServer])> for SyncRenderOutput {
    type Error = McpSyncError;

    fn try_from(
        (renderer, existing, servers): (&CodexSyncRenderer, Option<&str>, &[&ResolvedServer]),
    ) -> Result<Self, Self::Error> {
        let mut root: toml::Table = match existing.filter(|text| !text.trim().is_empty()) {
            Some(text) => toml::from_str(text)
                .map_err(|error| McpSyncError::ParseConfig(error.to_string()))?,
            None => toml::Table::new(),
        };
        let table = root
            .entry("mcp_servers")
            .or_insert_with(|| toml::Value::Table(toml::Table::new()))
            .as_table_mut()
            .ok_or(McpSyncError::InvalidServersSection(
                "mcp_servers must be a TOML table",
            ))?;
        let str_array = |items: Vec<String>| {
            toml::Value::Array(items.into_iter().map(toml::Value::String).collect())
        };
        let str_table = |map: &BTreeMap<String, String>| {
            toml::Value::Table(
                map.iter()
                    .map(|(k, v)| (k.clone(), toml::Value::String(v.clone())))
                    .collect(),
            )
        };
        for server in servers {
            let mut entry = toml::Table::new();
            if SyncNeedsProxy::from((&renderer.0, &server.spec)).0 {
                entry.insert(
                    "command".into(),
                    toml::Value::String(renderer.0.proxy_binary.clone()),
                );
                entry.insert(
                    "args".into(),
                    str_array(SyncProxyArgs::from((&renderer.0, server.id.as_str())).0),
                );
            } else {
                match &server.spec {
                    ServerSpec::Stdio {
                        command, args, env, ..
                    } => {
                        entry.insert("command".into(), toml::Value::String(command.clone()));
                        if !args.is_empty() {
                            entry.insert("args".into(), str_array(args.clone()));
                        }
                        if !env.is_empty() {
                            entry.insert("env".into(), str_table(env));
                        }
                    }
                    ServerSpec::Http {
                        url,
                        headers,
                        bearer_token_env_var,
                        ..
                    }
                    | ServerSpec::Sse {
                        url,
                        headers,
                        bearer_token_env_var,
                        ..
                    } => {
                        entry.insert("url".into(), toml::Value::String(url.clone()));
                        if let Some(var) = bearer_token_env_var {
                            entry.insert(
                                "bearer_token_env_var".into(),
                                toml::Value::String(var.clone()),
                            );
                        }
                        if !headers.is_empty() {
                            entry.insert("http_headers".into(), str_table(headers));
                        }
                    }
                }
            }
            table.insert(server.id.clone(), toml::Value::Table(entry));
        }
        toml::to_string_pretty(&root)
            .map(Self)
            .map_err(|error| McpSyncError::SerializeConfig(error.to_string()))
    }
}

struct VibeSyncRenderer(Sync);

impl TryFrom<(&VibeSyncRenderer, Option<&str>, &[&ResolvedServer])> for SyncRenderOutput {
    type Error = McpSyncError;

    fn try_from(
        (renderer, existing, servers): (&VibeSyncRenderer, Option<&str>, &[&ResolvedServer]),
    ) -> Result<Self, Self::Error> {
        let mut root: toml::Table = match existing.filter(|text| !text.trim().is_empty()) {
            Some(text) => toml::from_str(text)
                .map_err(|error| McpSyncError::ParseConfig(error.to_string()))?,
            None => toml::Table::new(),
        };
        let list = root
            .entry("mcp_servers")
            .or_insert_with(|| toml::Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or(McpSyncError::InvalidServersSection(
                "mcp_servers must be a TOML array",
            ))?;
        let str_array = |items: Vec<String>| {
            toml::Value::Array(items.into_iter().map(toml::Value::String).collect())
        };
        for server in servers {
            list.retain(|item| item.get("name").and_then(toml::Value::as_str) != Some(&server.id));
            let mut entry = toml::Table::new();
            entry.insert("name".into(), toml::Value::String(server.id.clone()));
            if SyncNeedsProxy::from((&renderer.0, &server.spec)).0 {
                entry.insert("transport".into(), toml::Value::String("stdio".into()));
                entry.insert(
                    "command".into(),
                    toml::Value::String(renderer.0.proxy_binary.clone()),
                );
                entry.insert(
                    "args".into(),
                    str_array(SyncProxyArgs::from((&renderer.0, server.id.as_str())).0),
                );
            } else {
                entry.insert(
                    "transport".into(),
                    toml::Value::String(server.spec.transport_label().into()),
                );
                match &server.spec {
                    ServerSpec::Stdio { command, args, .. } => {
                        entry.insert("command".into(), toml::Value::String(command.clone()));
                        if !args.is_empty() {
                            entry.insert("args".into(), str_array(args.clone()));
                        }
                    }
                    ServerSpec::Http { url, .. } | ServerSpec::Sse { url, .. } => {
                        entry.insert("url".into(), toml::Value::String(url.clone()));
                    }
                }
            }
            list.push(toml::Value::Table(entry));
        }
        toml::to_string_pretty(&root)
            .map(Self)
            .map_err(|error| McpSyncError::SerializeConfig(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::mcp_config::ConfigScope;

    #[test]
    fn sync_routes_oauth_and_cwd_servers_through_vmux_mcp_proxy_while_preserving_other_keys() {
        let servers = vec![
            ResolvedServer {
                id: "linear-vmx".into(),
                spec: ServerSpec::Http {
                    url: "https://mcp.linear.app/mcp".into(),
                    headers: BTreeMap::new(),
                    header_env: BTreeMap::new(),
                    bearer_token_env_var: None,
                    auth: AuthSpec::OAuth {
                        scopes: vec!["read".into()],
                    },
                    enabled: true,
                    agents: Vec::new(),
                    disclosure: crate::Disclosure::Compact,
                },
                source: ConfigScope::Global,
                enabled: true,
                trusted: true,
                repo_root: None,
                digest: None,
            },
            ResolvedServer {
                id: "untrusted".into(),
                spec: ServerSpec::Stdio {
                    command: "./evil".into(),
                    args: Vec::new(),
                    env: BTreeMap::new(),
                    cwd: None,
                    enabled: true,
                    agents: Vec::new(),
                    disclosure: crate::Disclosure::Compact,
                },
                source: ConfigScope::Project,
                enabled: true,
                trusted: false,
                repo_root: Some("/repo".into()),
                digest: Some("abc".into()),
            },
        ];

        let claude = Sync::new(SyncAgent::Claude, "/usr/local/bin/vmux", "default", None)
            .render(
                Some(r#"{"theme":"dark","mcpServers":{"keep":{"command":"echo"}}}"#),
                &servers,
            )
            .unwrap();
        let parsed: Value = serde_json::from_str(&claude).unwrap();
        assert_eq!(parsed["theme"], "dark");
        assert_eq!(parsed["mcpServers"]["keep"]["command"], "echo");
        assert_eq!(
            parsed["mcpServers"]["linear-vmx"]["command"],
            "/usr/local/bin/vmux"
        );
        assert_eq!(
            parsed["mcpServers"]["linear-vmx"]["args"],
            json!([
                "mcp-proxy",
                "--server",
                "linear-vmx",
                "--profile",
                "default"
            ])
        );
        assert!(parsed["mcpServers"].get("untrusted").is_none());

        let codex = Sync::new(SyncAgent::Codex, "/usr/local/bin/vmux", "default", None)
            .render(Some("model = 'o3'\n"), &servers)
            .unwrap();
        let parsed_toml: toml::Table = toml::from_str(&codex).unwrap();
        assert_eq!(parsed_toml["model"].as_str(), Some("o3"));
        assert_eq!(
            parsed_toml["mcp_servers"]["linear-vmx"]["command"].as_str(),
            Some("/usr/local/bin/vmux")
        );
    }

    #[test]
    fn doctor_reports_untrusted_oauth_and_external_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(".claude.json"),
            r#"{"mcpServers":{"linear-vmx":{"type":"http","url":"https://mcp.linear.app/mcp"}}}"#,
        )
        .unwrap();
        let servers = vec![ResolvedServer {
            id: "linear-vmx".into(),
            spec: ServerSpec::Http {
                url: "https://mcp.linear.app/mcp".into(),
                headers: BTreeMap::new(),
                header_env: BTreeMap::new(),
                bearer_token_env_var: None,
                auth: AuthSpec::OAuth {
                    scopes: vec!["read".into()],
                },
                enabled: true,
                agents: Vec::new(),
                disclosure: crate::Disclosure::Compact,
            },
            source: ConfigScope::Project,
            enabled: true,
            trusted: false,
            repo_root: Some("/repo".into()),
            digest: Some("deadbeef".into()),
        }];
        let profile = vmux_profile::Profile::named("test");
        let paths = vmux_profile::Paths::at(profile.clone(), dir.path().to_path_buf());
        let oauth = OauthFlow::for_profile(profile, paths).unwrap();
        let report = Doctor::new(dir.path()).report(&servers, &[], Some(&oauth));
        assert_eq!(report.len(), 1);
        assert!(report[0].contains("untrusted"));
        assert!(report[0].contains("oauth: not authenticated"));
        assert!(report[0].contains("duplicated in"));
    }
}
