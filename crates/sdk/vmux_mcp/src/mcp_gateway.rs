use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vmux_ecs::time::Clock;
use vmux_profile::{Profile, ProfilePaths};

use crate::mcp_config::{McpResolvedServer, McpServerSpec};
use crate::proxy::McpConfigLoader;

pub use handle::McpGatewayHandle;
use transport::ExternalConnection;

mod handle;
#[cfg(test)]
mod tests;
mod transport;

const CACHE_TTL: Duration = Duration::from_secs(60);
const MAX_CONNECTIONS: usize = 64;
const MAX_LIST_PAGES: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpGatewayError {
    InvalidToolName(String),
    Config(String),
    ServerUnavailable(String),
    Rpc(String),
    Stopped,
    Closed,
}

impl fmt::Display for McpGatewayError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidToolName(name) => {
                write!(formatter, "invalid external MCP tool name: {name}")
            }
            Self::Config(detail) | Self::Rpc(detail) => formatter.write_str(detail),
            Self::ServerUnavailable(server_id) => {
                write!(
                    formatter,
                    "external MCP server not enabled or trusted: {server_id}"
                )
            }
            Self::Stopped => formatter.write_str("external MCP gateway stopped"),
            Self::Closed => formatter.write_str("external MCP gateway closed before responding"),
        }
    }
}

impl std::error::Error for McpGatewayError {}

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

struct GatewayConnections {
    profile: Profile,
    paths: ProfilePaths,
    connections: BTreeMap<String, ActiveConnection>,
    tool_cache: BTreeMap<String, CachedTools>,
    next_id: u64,
    runtime: Option<vmux_ecs::TokioRuntime>,
}

impl GatewayConnections {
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
            if self.connections.len() >= MAX_CONNECTIONS
                && let Some(oldest) = self.connections.keys().next().cloned()
            {
                self.connections.remove(&oldest);
            }
            let init_id = self.next_request_id();
            let runtime = self
                .runtime
                .get_or_insert_with(vmux_ecs::TokioRuntime::new)
                .handle
                .clone();
            let connection = ExternalConnection::connect(
                server,
                &self.profile,
                &self.paths,
                workspace_root,
                init_id,
                &runtime,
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

struct ToolPageParser<'a> {
    server_id: &'a str,
}

impl ToolPageParser<'_> {
    fn collect(&self, value: &Value, tools: &mut Vec<ExternalToolDefinition>) -> Option<String> {
        if let Some(entries) = value.get("tools").and_then(Value::as_array) {
            for entry in entries {
                let Some(raw_name) = entry.get("name").and_then(Value::as_str) else {
                    continue;
                };
                tools.push(ExternalToolDefinition {
                    name: McpGateway::qualify(self.server_id, raw_name),
                    server: self.server_id.to_string(),
                    raw_name: raw_name.to_string(),
                    description: entry
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    input_schema: entry
                        .get("inputSchema")
                        .cloned()
                        .unwrap_or_else(|| json!({"type": "object"})),
                });
            }
        }
        value
            .get("nextCursor")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    }
}

struct GatewayToolFetcher {
    config_dir: PathBuf,
    profile_dir: PathBuf,
    cwd: Option<PathBuf>,
    allowed_servers: Option<BTreeSet<String>>,
}

impl GatewayToolFetcher {
    fn eligible_servers(&self) -> Result<(Vec<McpResolvedServer>, Option<PathBuf>), String> {
        let (servers, workspace_root) = McpConfigLoader {
            config_dir: self.config_dir.clone(),
            profile_dir: self.profile_dir.clone(),
            cwd: self.cwd.clone(),
        }
        .resolve_servers()?;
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
        &self,
        pool: &mut GatewayConnections,
        server: &McpResolvedServer,
        workspace_root: Option<PathBuf>,
    ) -> Result<Vec<ExternalToolDefinition>, String> {
        let clock = Clock::real();
        if let Some(cached) = pool.tool_cache.get(&server.id)
            && cached.spec == server.spec
            && clock.elapsed_since(cached.fetched_at) < CACHE_TTL
        {
            return Ok(cached.tools.clone());
        }
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen = BTreeSet::new();
        let mut completed = false;
        let parser = ToolPageParser {
            server_id: &server.id,
        };
        for _ in 0..MAX_LIST_PAGES {
            let params = match &cursor {
                Some(token) => json!({ "cursor": token }),
                None => json!({}),
            };
            let value = match pool.rpc(server, workspace_root.clone(), "tools/list", params) {
                Ok(value) => value,
                Err(error) => {
                    pool.connections.remove(&server.id);
                    return Err(error);
                }
            };
            let Some(next_token) = parser.collect(&value, &mut tools) else {
                completed = true;
                break;
            };
            if !seen.insert(next_token.clone()) {
                return Err(format!(
                    "MCP server {} returned repeated pagination cursor",
                    server.id
                ));
            }
            cursor = Some(next_token);
        }
        if !completed {
            return Err(format!(
                "MCP server {} exceeded maximum tool list pages",
                server.id
            ));
        }
        pool.tool_cache.insert(
            server.id.clone(),
            CachedTools {
                spec: server.spec.clone(),
                tools: tools.clone(),
                fetched_at: clock.now(),
            },
        );
        Ok(tools)
    }
}

struct GatewayDispatcher {
    fetcher: GatewayToolFetcher,
    pool: GatewayConnections,
}

impl GatewayDispatcher {
    fn new(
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
            fetcher: GatewayToolFetcher {
                config_dir,
                profile_dir,
                cwd,
                allowed_servers,
            },
            pool: GatewayConnections {
                profile,
                paths,
                connections: BTreeMap::new(),
                tool_cache: BTreeMap::new(),
                next_id: 1,
                runtime: None,
            },
        }
    }

    fn list_filtered(
        &mut self,
        predicate: impl Fn(&McpResolvedServer) -> bool,
    ) -> ExternalListOutcome {
        let (servers, workspace_root) = match self.fetcher.eligible_servers() {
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
            if !predicate(server) {
                continue;
            }
            match self
                .fetcher
                .fetch_server_tools(&mut self.pool, server, workspace_root.clone())
            {
                Ok(tools) => outcome.tools.extend(tools),
                Err(error) => {
                    outcome.server_errors.insert(server.id.clone(), error);
                }
            }
        }
        outcome
    }

    fn describe_servers(&mut self, requested_servers: &[String]) -> ExternalListOutcome {
        let wanted: BTreeSet<String> = requested_servers
            .iter()
            .map(|server| server.trim().to_string())
            .filter(|server| !server.is_empty())
            .collect();
        if wanted.is_empty() {
            return ExternalListOutcome::default();
        }
        self.list_filtered(|server| wanted.contains(&server.id))
    }

    fn call_tool(
        &mut self,
        qualified_name: &str,
        arguments: Value,
    ) -> Result<Value, McpGatewayError> {
        let (server_id, raw_name) = McpGateway::split_qualified_name(qualified_name)
            .ok_or_else(|| McpGatewayError::InvalidToolName(qualified_name.to_string()))?;
        let (servers, workspace_root) = self
            .fetcher
            .eligible_servers()
            .map_err(McpGatewayError::Config)?;
        let server = servers
            .into_iter()
            .find(|candidate| candidate.id == server_id)
            .ok_or_else(|| McpGatewayError::ServerUnavailable(server_id.to_string()))?;
        let params = json!({ "name": raw_name, "arguments": arguments });
        let result = self
            .pool
            .rpc(&server, workspace_root, "tools/call", params)
            .map_err(McpGatewayError::Rpc);
        if result.is_err() {
            self.pool.connections.remove(server_id);
        }
        result
    }
}

pub struct McpGateway {
    dispatcher: GatewayDispatcher,
}

impl McpGateway {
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
        let (config_dir, profile_dir) = (paths.config(), paths.profile());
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
        Self::with_dirs(
            profile,
            paths,
            root.join("config"),
            root.join("profile"),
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
        Self {
            dispatcher: GatewayDispatcher::new(
                profile,
                paths,
                config_dir,
                profile_dir,
                cwd,
                allowed_servers,
            ),
        }
    }

    pub(super) fn attach_runtime(&mut self, runtime: vmux_ecs::TokioRuntime) {
        self.dispatcher.pool.runtime = Some(runtime);
    }

    pub fn qualify(server_id: &str, tool_name: &str) -> String {
        format!("{server_id}{}{tool_name}", Self::SEPARATOR)
    }

    pub fn split_qualified_name(name: &str) -> Option<(&str, &str)> {
        let (server, tool) = name.split_once(Self::SEPARATOR)?;
        (!server.is_empty() && !tool.is_empty()).then_some((server, tool))
    }

    pub fn list_tools(&mut self, server_filter: Option<&str>) -> ExternalListOutcome {
        let filter = server_filter
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);
        self.dispatcher.list_filtered(|server| {
            filter
                .as_ref()
                .is_none_or(|target| server.id.to_ascii_lowercase() == *target)
        })
    }

    pub fn describe_servers(&mut self, requested_servers: &[String]) -> ExternalListOutcome {
        self.dispatcher.describe_servers(requested_servers)
    }

    pub fn call_tool(
        &mut self,
        qualified_name: &str,
        arguments: Value,
    ) -> Result<Value, McpGatewayError> {
        self.dispatcher.call_tool(qualified_name, arguments)
    }
}
