use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vmux_profile::{Profile, ProfilePaths};

use crate::driver::proxy::ProxyTransport;
use crate::mcp_config::{McpResolvedServer, McpServerSpec};

pub use handle::McpGatewayHandle;
use transport::ExternalConnection;

mod handle;
#[cfg(test)]
mod tests;
mod transport;

#[derive(Clone, Debug, PartialEq)]
pub struct ExternalToolDefinition {
    pub name: String,
    pub server: String,
    pub raw_name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExternalListOutcome {
    pub tools: Vec<ExternalToolDefinition>,
    pub server_errors: BTreeMap<String, String>,
    pub configured_servers: Vec<String>,
}

struct ActiveConnection {
    spec: McpServerSpec,
    connection: ExternalConnection,
}

struct CachedTools {
    spec: McpServerSpec,
    tools: Vec<ExternalToolDefinition>,
    fetched_at: Instant,
}

pub struct McpGateway {
    profile: Profile,
    paths: ProfilePaths,
    config_dir: PathBuf,
    profile_dir: PathBuf,
    cwd: Option<PathBuf>,
    allowed_servers: Option<BTreeSet<String>>,
    connections: BTreeMap<String, ActiveConnection>,
    tool_cache: BTreeMap<String, CachedTools>,
    next_id: u64,
}

impl McpGateway {
    const CACHE_TTL: Duration = Duration::from_secs(60);
    const MAX_CONNECTIONS: usize = 64;
    const MAX_LIST_PAGES: usize = 20;
    pub const SEPARATOR: &'static str = "__";

    pub fn for_current_profile(
        profile_override: Option<&str>,
        cwd: Option<PathBuf>,
        allowed_servers: Option<Vec<String>>,
    ) -> Self {
        let current = ProfilePaths::current();
        let profile = profile_override
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(Profile::named)
            .unwrap_or_else(Profile::current);
        let paths = ProfilePaths::at(profile.clone(), current.shared_data());
        let config_dir = paths.config();
        let profile_dir = paths.profile();
        Self::with_dirs(
            profile,
            paths,
            config_dir,
            profile_dir,
            cwd,
            allowed_servers,
        )
    }

    pub fn at_dir(
        profile_name: &str,
        root: PathBuf,
        cwd: Option<PathBuf>,
        allowed_servers: Option<Vec<String>>,
    ) -> Self {
        let profile = Profile::named(profile_name);
        let paths = ProfilePaths::at(profile.clone(), root.clone());
        let config_dir = root.join("config");
        let profile_dir = root.join("profile");
        Self::with_dirs(
            profile,
            paths,
            config_dir,
            profile_dir,
            cwd,
            allowed_servers,
        )
    }

    pub fn with_dirs(
        profile: Profile,
        paths: ProfilePaths,
        config_dir: PathBuf,
        profile_dir: PathBuf,
        cwd: Option<PathBuf>,
        allowed_servers: Option<Vec<String>>,
    ) -> Self {
        let allowed_servers = allowed_servers.map(|names| {
            names
                .into_iter()
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty() && name != "vmux")
                .collect()
        });
        Self {
            profile,
            paths,
            config_dir,
            profile_dir,
            cwd,
            allowed_servers,
            connections: BTreeMap::new(),
            tool_cache: BTreeMap::new(),
            next_id: 1,
        }
    }

    pub fn qualify(server_id: &str, tool_name: &str) -> String {
        format!("{server_id}{}{tool_name}", Self::SEPARATOR)
    }

    pub fn split_qualified_name(name: &str) -> Option<(&str, &str)> {
        let (server, tool) = name.split_once(Self::SEPARATOR)?;
        if server.is_empty() || tool.is_empty() {
            return None;
        }
        Some((server, tool))
    }

    pub fn list_tools(&mut self, server_filter: Option<&str>) -> ExternalListOutcome {
        let (servers, workspace_root) = match self.eligible_servers() {
            Ok(resolved) => resolved,
            Err(error) => {
                let mut outcome = ExternalListOutcome::default();
                outcome.server_errors.insert("config".to_string(), error);
                return outcome;
            }
        };
        let mut outcome = ExternalListOutcome {
            configured_servers: servers.iter().map(|server| server.id.clone()).collect(),
            ..Default::default()
        };
        let filter = server_filter
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);
        for server in &servers {
            if let Some(target) = &filter
                && server.id.to_ascii_lowercase() != *target
            {
                continue;
            }
            match self.fetch_server_tools(server, workspace_root.clone()) {
                Ok(tools) => outcome.tools.extend(tools),
                Err(error) => {
                    outcome.server_errors.insert(server.id.clone(), error);
                }
            }
        }
        outcome
    }

    pub fn describe_servers(&mut self, requested_servers: &[String]) -> ExternalListOutcome {
        let wanted: BTreeSet<String> = requested_servers
            .iter()
            .map(|server| server.trim().to_string())
            .filter(|server| !server.is_empty())
            .collect();
        if wanted.is_empty() {
            return ExternalListOutcome::default();
        }
        let (servers, workspace_root) = match self.eligible_servers() {
            Ok(resolved) => resolved,
            Err(error) => {
                let mut outcome = ExternalListOutcome::default();
                outcome.server_errors.insert("config".to_string(), error);
                return outcome;
            }
        };
        let mut outcome = ExternalListOutcome {
            configured_servers: servers.iter().map(|server| server.id.clone()).collect(),
            ..Default::default()
        };
        for server in &servers {
            if !wanted.contains(&server.id) {
                continue;
            }
            match self.fetch_server_tools(server, workspace_root.clone()) {
                Ok(tools) => outcome.tools.extend(tools),
                Err(error) => {
                    outcome.server_errors.insert(server.id.clone(), error);
                }
            }
        }
        outcome
    }

    pub fn call_tool(&mut self, qualified_name: &str, arguments: Value) -> Result<Value, String> {
        let (server_id, raw_name) = Self::split_qualified_name(qualified_name)
            .ok_or_else(|| format!("invalid external MCP tool name: {qualified_name}"))?;
        let (servers, workspace_root) = self.eligible_servers()?;
        let server = servers
            .into_iter()
            .find(|candidate| candidate.id == server_id)
            .ok_or_else(|| format!("external MCP server not enabled or trusted: {server_id}"))?;
        let params = json!({
            "name": raw_name,
            "arguments": arguments,
        });
        let result = self.rpc(&server, workspace_root, "tools/call", params);
        if result.is_err() {
            self.connections.remove(server_id);
        }
        result
    }

    fn eligible_servers(&self) -> Result<(Vec<McpResolvedServer>, Option<PathBuf>), String> {
        let (servers, workspace_root) = ProxyTransport::resolve_servers(
            &self.config_dir,
            &self.profile_dir,
            self.cwd.as_deref(),
        )?;
        let filtered = servers
            .into_iter()
            .filter(|server| {
                server.enabled
                    && server.trusted
                    && self
                        .allowed_servers
                        .as_ref()
                        .is_none_or(|allowed| allowed.contains(&server.id))
            })
            .collect();
        Ok((filtered, workspace_root))
    }

    fn fetch_server_tools(
        &mut self,
        server: &McpResolvedServer,
        workspace_root: Option<PathBuf>,
    ) -> Result<Vec<ExternalToolDefinition>, String> {
        if let Some(cached) = self.tool_cache.get(&server.id)
            && cached.spec == server.spec
            && cached.fetched_at.elapsed() < Self::CACHE_TTL
        {
            return Ok(cached.tools.clone());
        }
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..Self::MAX_LIST_PAGES {
            let params = match &cursor {
                Some(token) => json!({ "cursor": token }),
                None => json!({}),
            };
            let value = match self.rpc(server, workspace_root.clone(), "tools/list", params) {
                Ok(value) => value,
                Err(error) => {
                    self.connections.remove(&server.id);
                    return Err(error);
                }
            };
            if let Some(entries) = value.get("tools").and_then(Value::as_array) {
                for entry in entries {
                    let Some(raw_name) = entry.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    let description = entry
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let input_schema = entry
                        .get("inputSchema")
                        .cloned()
                        .unwrap_or_else(|| json!({"type": "object"}));
                    tools.push(ExternalToolDefinition {
                        name: Self::qualify(&server.id, raw_name),
                        server: server.id.clone(),
                        raw_name: raw_name.to_string(),
                        description,
                        input_schema,
                    });
                }
            }
            let next = value
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            if next.is_none() || next == cursor {
                break;
            }
            cursor = next;
        }
        self.tool_cache.insert(
            server.id.clone(),
            CachedTools {
                spec: server.spec.clone(),
                tools: tools.clone(),
                fetched_at: Instant::now(),
            },
        );
        Ok(tools)
    }

    fn rpc(
        &mut self,
        server: &McpResolvedServer,
        workspace_root: Option<PathBuf>,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        let stale = self
            .connections
            .get(&server.id)
            .is_some_and(|active| active.spec != server.spec);
        if stale {
            self.connections.remove(&server.id);
            self.tool_cache.remove(&server.id);
        }
        if !self.connections.contains_key(&server.id) {
            if self.connections.len() >= Self::MAX_CONNECTIONS
                && let Some(oldest) = self.connections.keys().next().cloned()
            {
                self.connections.remove(&oldest);
            }
            let init_id = self.next_request_id();
            let connection = ExternalConnection::connect(
                server,
                &self.profile,
                &self.paths,
                workspace_root,
                init_id,
            )?;
            self.connections.insert(
                server.id.clone(),
                ActiveConnection {
                    spec: server.spec.clone(),
                    connection,
                },
            );
        }
        let id = self.next_request_id();
        let active = self
            .connections
            .get_mut(&server.id)
            .ok_or_else(|| format!("missing connection for {}", server.id))?;
        active.connection.send_rpc(id, method, params)
    }

    fn next_request_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }
}
