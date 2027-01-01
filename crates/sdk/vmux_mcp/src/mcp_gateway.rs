use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vmux_ecs::time::Clock;
use vmux_profile::{Paths, Profile, StateDirectory};

use crate::mcp_config::{ResolvedServer, ServerSpec};
use crate::proxy::{McpConfigLoader, ResolvedConfigServers};

pub(crate) use handle::ExternalToolOutput;
pub use handle::GatewayHandle;
use transport::{ExternalConnection, RpcResponse};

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

impl Error for McpGatewayError {}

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
    spec: ServerSpec,
    connection: ExternalConnection,
}

struct CachedTools {
    spec: ServerSpec,
    tools: Vec<ExternalToolDefinition>,
    fetched_at: Instant,
}

struct GatewayConnections {
    profile: Profile,
    paths: Paths,
    connections: BTreeMap<String, ActiveConnection>,
    tool_cache: BTreeMap<String, CachedTools>,
    next_id: u64,
    runtime: Option<vmux_ecs::AsyncRuntime>,
}

impl
    TryFrom<(
        &mut GatewayConnections,
        &ResolvedServer,
        Option<PathBuf>,
        &str,
        Value,
    )> for RpcResponse
{
    type Error = String;

    fn try_from(
        (pool, server, workspace_root, method, params): (
            &mut GatewayConnections,
            &ResolvedServer,
            Option<PathBuf>,
            &str,
            Value,
        ),
    ) -> Result<Self, Self::Error> {
        let stale = pool
            .connections
            .get(&server.id)
            .is_some_and(|active| active.spec != server.spec);
        if stale {
            pool.connections.remove(&server.id);
            pool.tool_cache.remove(&server.id);
        }
        if !pool.connections.contains_key(&server.id) {
            if pool.connections.len() >= MAX_CONNECTIONS
                && let Some(oldest) = pool.connections.keys().next().cloned()
            {
                pool.connections.remove(&oldest);
            }
            let init_id = pool.next_id;
            pool.next_id = pool.next_id.wrapping_add(1).max(1);
            let runtime = pool
                .runtime
                .get_or_insert_with(vmux_ecs::AsyncRuntime::new)
                .handle
                .clone();
            let connection = ExternalConnection::try_from((
                server,
                &pool.profile,
                &pool.paths,
                workspace_root,
                init_id,
                &runtime,
            ))?;
            pool.connections.insert(
                server.id.clone(),
                ActiveConnection {
                    spec: server.spec.clone(),
                    connection,
                },
            );
        }
        let id = pool.next_id;
        pool.next_id = pool.next_id.wrapping_add(1).max(1);
        let active = pool
            .connections
            .get_mut(&server.id)
            .ok_or_else(|| format!("missing connection for {}", server.id))?;
        Self::try_from((&mut active.connection, id, method, params))
    }
}

struct GatewayToolFetcher {
    config_dir: PathBuf,
    profile_dir: PathBuf,
    cwd: Option<PathBuf>,
    allowed_servers: Option<BTreeSet<String>>,
}

impl TryFrom<&GatewayToolFetcher> for (Vec<ResolvedServer>, Option<PathBuf>) {
    type Error = String;

    fn try_from(fetcher: &GatewayToolFetcher) -> Result<Self, Self::Error> {
        let ResolvedConfigServers(servers, workspace_root) =
            ResolvedConfigServers::try_from(&McpConfigLoader {
                config_dir: fetcher.config_dir.clone(),
                profile_dir: fetcher.profile_dir.clone(),
                cwd: fetcher.cwd.clone(),
            })?;
        let filtered = servers
            .into_iter()
            .filter(|server| {
                server.enabled
                    && server.trusted
                    && fetcher
                        .allowed_servers
                        .as_ref()
                        .is_none_or(|allowed| allowed.contains(&server.id))
            })
            .collect();
        Ok((filtered, workspace_root))
    }
}

struct FetchedServerTools(Vec<ExternalToolDefinition>);

impl
    TryFrom<(
        &GatewayToolFetcher,
        &mut GatewayConnections,
        &ResolvedServer,
        Option<PathBuf>,
    )> for FetchedServerTools
{
    type Error = String;

    fn try_from(
        (_fetcher, pool, server, workspace_root): (
            &GatewayToolFetcher,
            &mut GatewayConnections,
            &ResolvedServer,
            Option<PathBuf>,
        ),
    ) -> Result<Self, Self::Error> {
        let clock = Clock::default();
        if let Some(cached) = pool.tool_cache.get(&server.id)
            && cached.spec == server.spec
            && &*clock - cached.fetched_at < CACHE_TTL
        {
            return Ok(Self(cached.tools.clone()));
        }
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen = BTreeSet::new();
        let mut completed = false;
        for _ in 0..MAX_LIST_PAGES {
            let params = match &cursor {
                Some(token) => json!({ "cursor": token }),
                None => json!({}),
            };
            let value = match RpcResponse::try_from((
                &mut *pool,
                server,
                workspace_root.clone(),
                "tools/list",
                params,
            )) {
                Ok(RpcResponse(value)) => value,
                Err(error) => {
                    pool.connections.remove(&server.id);
                    return Err(error);
                }
            };
            if let Some(entries) = value.get("tools").and_then(Value::as_array) {
                for entry in entries {
                    let Some(raw_name) = entry.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    tools.push(ExternalToolDefinition {
                        name: format!("{}{}{raw_name}", server.id, Gateway::SEPARATOR),
                        server: server.id.clone(),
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
            let Some(next_token) = value
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
            else {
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
                fetched_at: Instant::from(&*clock),
            },
        );
        Ok(Self(tools))
    }
}

struct GatewayDispatcher {
    fetcher: GatewayToolFetcher,
    pool: GatewayConnections,
}

impl From<GatewayInitArgs> for GatewayDispatcher {
    fn from(
        (profile, paths, config_dir, profile_dir, cwd, allowed_servers): GatewayInitArgs,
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
}

impl<F: Fn(&ResolvedServer) -> bool> From<(&mut GatewayDispatcher, F)> for ExternalListOutcome {
    fn from((dispatcher, predicate): (&mut GatewayDispatcher, F)) -> Self {
        let (servers, workspace_root) =
            match <(Vec<ResolvedServer>, Option<PathBuf>)>::try_from(&dispatcher.fetcher) {
                Ok(resolved) => resolved,
                Err(error) => {
                    let mut outcome = Self::default();
                    outcome.server_errors.insert("config".to_string(), error);
                    return outcome;
                }
            };
        let mut outcome = Self {
            configured_servers: servers.iter().map(|server| server.id.clone()).collect(),
            ..Default::default()
        };
        for server in &servers {
            if !predicate(server) {
                continue;
            }
            match FetchedServerTools::try_from((
                &dispatcher.fetcher,
                &mut dispatcher.pool,
                server,
                workspace_root.clone(),
            )) {
                Ok(FetchedServerTools(tools)) => outcome.tools.extend(tools),
                Err(error) => {
                    outcome.server_errors.insert(server.id.clone(), error);
                }
            }
        }
        outcome
    }
}

pub struct Gateway {
    dispatcher: GatewayDispatcher,
}

impl From<(Option<&str>, Option<PathBuf>, Option<Vec<String>>)> for Gateway {
    fn from(
        (profile_override, cwd, allowed): (Option<&str>, Option<PathBuf>, Option<Vec<String>>),
    ) -> Self {
        let current = Paths::from(());
        let profile = profile_override
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(Profile::from)
            .unwrap_or_else(|| Profile::from(()));
        let paths = Paths::from((profile.clone(), current.data));
        let (config_dir, profile_dir) =
            (paths.config.clone(), PathBuf::from(StateDirectory(&paths)));
        Self::from((profile, paths, config_dir, profile_dir, cwd, allowed))
    }
}

impl From<(&str, PathBuf, Option<PathBuf>, Option<Vec<String>>)> for Gateway {
    fn from(
        (profile_name, root, cwd, allowed): (&str, PathBuf, Option<PathBuf>, Option<Vec<String>>),
    ) -> Self {
        let profile = Profile::from(profile_name);
        let paths = Paths::from((profile.clone(), root.clone()));
        let (config_dir, profile_dir) = (root.join("config"), root.join("profile"));
        Self::from((profile, paths, config_dir, profile_dir, cwd, allowed))
    }
}

type GatewayInitArgs = (
    Profile,
    Paths,
    PathBuf,
    PathBuf,
    Option<PathBuf>,
    Option<Vec<String>>,
);

impl From<GatewayInitArgs> for Gateway {
    fn from(args: GatewayInitArgs) -> Self {
        Self {
            dispatcher: GatewayDispatcher::from(args),
        }
    }
}

impl Gateway {
    pub const SEPARATOR: &'static str = "__";
}

pub(super) struct GatewayRuntimeAttached;

impl From<(&mut Gateway, vmux_ecs::AsyncRuntime)> for GatewayRuntimeAttached {
    fn from((gateway, runtime): (&mut Gateway, vmux_ecs::AsyncRuntime)) -> Self {
        gateway.dispatcher.pool.runtime = Some(runtime);
        Self
    }
}

pub struct QualifiedToolName<'a>(pub &'a str, pub &'a str);

impl<'a> TryFrom<&'a str> for QualifiedToolName<'a> {
    type Error = ();

    fn try_from(name: &'a str) -> Result<Self, Self::Error> {
        let (server, tool) = name.split_once(Gateway::SEPARATOR).ok_or(())?;
        (!server.is_empty() && !tool.is_empty())
            .then_some(Self(server, tool))
            .ok_or(())
    }
}

impl From<(&mut Gateway, Option<&str>)> for ExternalListOutcome {
    fn from((gateway, server_filter): (&mut Gateway, Option<&str>)) -> Self {
        let filter = server_filter
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);
        Self::from((&mut gateway.dispatcher, |server: &ResolvedServer| {
            filter
                .as_ref()
                .is_none_or(|target| server.id.to_ascii_lowercase() == *target)
        }))
    }
}

impl From<(&mut Gateway, &[String])> for ExternalListOutcome {
    fn from((gateway, requested_servers): (&mut Gateway, &[String])) -> Self {
        let wanted: BTreeSet<String> = requested_servers
            .iter()
            .map(|server| server.trim().to_string())
            .filter(|server| !server.is_empty())
            .collect();
        if wanted.is_empty() {
            return Self::default();
        }
        Self::from((&mut gateway.dispatcher, |server: &ResolvedServer| {
            wanted.contains(&server.id)
        }))
    }
}

pub struct ExternalToolCall(pub Value);

impl TryFrom<(&mut Gateway, &str, Value)> for ExternalToolCall {
    type Error = McpGatewayError;

    fn try_from(
        (gateway, qualified_name, arguments): (&mut Gateway, &str, Value),
    ) -> Result<Self, Self::Error> {
        let QualifiedToolName(server_id, raw_name) = QualifiedToolName::try_from(qualified_name)
            .map_err(|()| McpGatewayError::InvalidToolName(qualified_name.to_string()))?;
        let (servers, workspace_root) =
            <(Vec<ResolvedServer>, Option<PathBuf>)>::try_from(&gateway.dispatcher.fetcher)
                .map_err(McpGatewayError::Config)?;
        let server = servers
            .into_iter()
            .find(|candidate| candidate.id == server_id)
            .ok_or_else(|| McpGatewayError::ServerUnavailable(server_id.to_string()))?;
        let params = json!({ "name": raw_name, "arguments": arguments });
        let result = RpcResponse::try_from((
            &mut gateway.dispatcher.pool,
            &server,
            workspace_root,
            "tools/call",
            params,
        ));
        if result.is_err() {
            gateway.dispatcher.pool.connections.remove(server_id);
        }
        result.map(|r| Self(r.0)).map_err(McpGatewayError::Rpc)
    }
}
