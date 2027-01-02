use std::env;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliOutcome};

use super::{
    McpCliTarget, Stage, WaitingMcpAuth, WaitingMcpDoctor, WaitingMcpList, WaitingMcpMutation,
    WaitingMcpSync, WaitingMcpTrust,
};
use crate::mcp_config::ResolvedWorkspaceRoot;
use crate::mcp_proxy::{McpProxyError, ProxyStdioOutcome};
use crate::proxy::{McpConfigLoader, ResolvedConfigServers};
use vmux_tool::Store;

pub(super) struct McpDispatchPlugin;

impl Plugin for McpDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (route_read, route_write, route_auth, route_ops, route_proxy).in_set(Stage::RouteMcp),
        );
    }
}

fn route_read(
    invocations: Query<(Entity, &CliInvocation, Option<&Store>), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation, store) in &invocations {
        let store = store.cloned().unwrap_or_default();
        let profile_dir =
            PathBuf::from(vmux_profile::StateDirectory(&vmux_profile::Paths::from(())));
        let mut target = commands.entity(entity);
        match invocation.command.as_str() {
            "tool.mcp.list" => {
                let cwd = CliArgOsValue::from((invocation, "cwd"))
                    .0
                    .map(PathBuf::from)
                    .or_else(|| env::current_dir().ok());
                target.insert((
                    WaitingMcpList,
                    crate::PendingMcpResolve {
                        config_dir: store.paths.config_dir.to_path_buf(),
                        profile_dir,
                        cwd,
                        agent_id: None,
                        env: Vec::new(),
                    },
                ));
            }
            "tool.mcp.trust" => {
                let Some(id) = CliArgValue::from((invocation, "id")).0 else {
                    target.insert(CliOutcome(Err("MCP server ID is required".into())));
                    continue;
                };
                let cwd = CliArgOsValue::from((invocation, "cwd"))
                    .0
                    .map(PathBuf::from)
                    .or_else(|| env::current_dir().ok());
                target.insert((
                    WaitingMcpTrust {
                        id: id.to_string(),
                        trust_path: profile_dir.join("mcp-trust.ron"),
                    },
                    crate::PendingMcpResolve {
                        config_dir: store.paths.config_dir.to_path_buf(),
                        profile_dir,
                        cwd,
                        agent_id: None,
                        env: Vec::new(),
                    },
                ));
            }
            _ => {}
        }
    }
}

impl TryFrom<&CliInvocation> for crate::ServerSpec {
    type Error = String;

    fn try_from(invocation: &CliInvocation) -> Result<Self, Self::Error> {
        let value = |id: &str| CliArgValue::from((invocation, id)).0;
        let flag = |id: &str| CliFlag::from((invocation, id)).0;
        if let Some(command) = value("command") {
            let args = value("args")
                .map(|raw| raw.split_whitespace().map(str::to_string).collect())
                .unwrap_or_default();
            let cwd = value("cwd").map(str::to_string);
            return Ok(Self::Stdio {
                command: command.to_string(),
                args,
                env: Default::default(),
                cwd,
                enabled: true,
                agents: Vec::new(),
                disclosure: crate::Disclosure::Compact,
            });
        }
        if let Some(url) = value("url") {
            let bearer = value("bearer_env").map(str::to_string);
            let auth = if flag("oauth") {
                let scopes = value("scopes")
                    .map(|raw| raw.split_whitespace().map(str::to_string).collect())
                    .unwrap_or_default();
                crate::AuthSpec::OAuth { scopes }
            } else {
                crate::AuthSpec::None
            };
            let transport = value("transport").unwrap_or("http").to_ascii_lowercase();
            return match transport.as_str() {
                "sse" => Ok(Self::Sse {
                    url: url.to_string(),
                    headers: Default::default(),
                    header_env: Default::default(),
                    bearer_token_env_var: bearer,
                    auth,
                    enabled: true,
                    agents: Vec::new(),
                    disclosure: crate::Disclosure::Compact,
                }),
                "http" => Ok(Self::Http {
                    url: url.to_string(),
                    headers: Default::default(),
                    header_env: Default::default(),
                    bearer_token_env_var: bearer,
                    auth,
                    enabled: true,
                    agents: Vec::new(),
                    disclosure: crate::Disclosure::Compact,
                }),
                other => Err(format!("unsupported MCP transport: {other}")),
            };
        }
        Err("either --command or --url is required".to_string())
    }
}

fn route_write(
    invocations: Query<(Entity, &CliInvocation, Option<&Store>), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation, store) in &invocations {
        let store = store.cloned().unwrap_or_default();
        let value = |id: &str| CliArgValue::from((invocation, id)).0;
        let value_os = |id: &str| CliArgOsValue::from((invocation, id)).0;
        let target_path = if let Some(dir) = value_os("local") {
            let dir_path = PathBuf::from(dir);
            ResolvedWorkspaceRoot::from(dir_path.as_path())
                .0
                .map(|workspace| workspace.primary_root)
                .unwrap_or(dir_path)
                .join(".vmux")
                .join("mcp.local.ron")
        } else if let Some(dir) = value_os("project") {
            let dir_path = PathBuf::from(dir);
            ResolvedWorkspaceRoot::from(dir_path.as_path())
                .0
                .map(|workspace| workspace.checkout_root)
                .unwrap_or(dir_path)
                .join(".vmux")
                .join("mcp.ron")
        } else {
            store.paths.config_dir.join("mcp.ron")
        };
        let mut target = commands.entity(entity);
        match invocation.command.as_str() {
            "tool.mcp.add" => {
                let Some(id) = value("id") else {
                    target.insert(CliOutcome(Err("MCP server ID is required".into())));
                    continue;
                };
                match crate::ServerSpec::try_from(invocation) {
                    Ok(spec) => {
                        target.insert((
                            WaitingMcpMutation,
                            McpCliTarget,
                            crate::SaveEntry {
                                path: target_path,
                                id: id.to_string(),
                                entry: crate::ServerOverride::Define(spec),
                                summary: format!("saved MCP server {id}"),
                            },
                        ));
                    }
                    Err(error) => {
                        target.insert(CliOutcome(Err(error)));
                    }
                }
            }
            "tool.mcp.remove" => {
                let Some(id) = value("id") else {
                    target.insert(CliOutcome(Err("MCP server ID is required".into())));
                    continue;
                };
                target.insert((
                    WaitingMcpMutation,
                    McpCliTarget,
                    crate::DeleteEntry {
                        path: target_path,
                        id: id.to_string(),
                        summary: format!("removed MCP server {id}"),
                        ignore_missing: false,
                    },
                ));
            }
            "tool.mcp.enable" | "tool.mcp.disable" => {
                let Some(id) = value("id") else {
                    target.insert(CliOutcome(Err("MCP server ID is required".into())));
                    continue;
                };
                let enable = invocation.command == "tool.mcp.enable";
                let entry = if enable {
                    crate::ServerOverride::Enable
                } else {
                    crate::ServerOverride::Disable
                };
                let verb = if enable { "enabled" } else { "disabled" };
                target.insert((
                    WaitingMcpMutation,
                    McpCliTarget,
                    crate::SaveEntry {
                        path: target_path,
                        id: id.to_string(),
                        entry,
                        summary: format!("{verb} MCP server {id}"),
                    },
                ));
            }
            _ => {}
        }
    }
}

fn route_auth(
    invocations: Query<(Entity, &CliInvocation, Option<&Store>), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation, store) in &invocations {
        let store = store.cloned().unwrap_or_default();
        let paths = vmux_profile::Paths::from(());
        let profile = vmux_profile::Profile::from(());
        let profile_dir = PathBuf::from(vmux_profile::StateDirectory(&paths));
        let mut target = commands.entity(entity);
        match invocation.command.as_str() {
            "tool.mcp.auth" => {
                let Some(id) = CliArgValue::from((invocation, "id")).0 else {
                    target.insert(CliOutcome(Err("MCP server ID is required".into())));
                    continue;
                };
                let cwd = CliArgOsValue::from((invocation, "cwd"))
                    .0
                    .map(PathBuf::from)
                    .or_else(|| env::current_dir().ok());
                target.insert((
                    WaitingMcpAuth {
                        id: id.to_string(),
                        profile,
                        paths,
                    },
                    crate::PendingMcpResolve {
                        config_dir: store.paths.config_dir.to_path_buf(),
                        profile_dir,
                        cwd,
                        agent_id: None,
                        env: Vec::new(),
                    },
                ));
            }
            "tool.mcp.logout" => {
                let Some(id) = CliArgValue::from((invocation, "id")).0 else {
                    target.insert(CliOutcome(Err("MCP server ID is required".into())));
                    continue;
                };
                let result = crate::OauthFlow::try_from((profile, paths))
                    .and_then(|flow| crate::mcp_oauth::OauthLoggedOut::try_from((&flow, id)))
                    .map(|_| {
                        println!("logged out MCP server {id}");
                        0
                    })
                    .map_err(|error| error.to_string());
                target.insert(CliOutcome(result));
            }
            _ => {}
        }
    }
}

fn route_ops(
    invocations: Query<(Entity, &CliInvocation, Option<&Store>), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation, store) in &invocations {
        let store = store.cloned().unwrap_or_default();
        let paths = vmux_profile::Paths::from(());
        let profile = vmux_profile::Profile::from(());
        let profile_dir = PathBuf::from(vmux_profile::StateDirectory(&paths));
        let profile_name = profile.id.clone();
        let mut target = commands.entity(entity);
        match invocation.command.as_str() {
            "tool.mcp.doctor" => {
                let cwd = CliArgOsValue::from((invocation, "cwd"))
                    .0
                    .map(PathBuf::from)
                    .or_else(|| env::current_dir().ok());
                target.insert((
                    WaitingMcpDoctor {
                        home: store.paths.home.to_path_buf(),
                        profile,
                        paths,
                    },
                    crate::PendingMcpResolve {
                        config_dir: store.paths.config_dir.to_path_buf(),
                        profile_dir,
                        cwd,
                        agent_id: None,
                        env: Vec::new(),
                    },
                ));
            }
            "tool.mcp.sync" => {
                let Some(agent_raw) = CliArgValue::from((invocation, "agent")).0 else {
                    target.insert(CliOutcome(Err("--agent is required".into())));
                    continue;
                };
                let agent = match crate::SyncAgent::try_from(agent_raw) {
                    Ok(agent) => agent,
                    Err(error) => {
                        target.insert(CliOutcome(Err(error.to_string())));
                        continue;
                    }
                };
                let cwd = CliArgOsValue::from((invocation, "cwd"))
                    .0
                    .map(PathBuf::from);
                target.insert((
                    WaitingMcpSync {
                        agent,
                        home: store.paths.home.to_path_buf(),
                        profile_name,
                        cwd: cwd.clone(),
                        dry_run: CliFlag::from((invocation, "dry_run")).0,
                    },
                    crate::PendingMcpResolve {
                        config_dir: store.paths.config_dir.to_path_buf(),
                        profile_dir,
                        cwd,
                        agent_id: None,
                        env: Vec::new(),
                    },
                ));
            }
            _ => {}
        }
    }
}

fn route_proxy(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "mcp.proxy" {
            continue;
        }
        let Some(server_id) = CliArgValue::from((invocation, "server")).0 else {
            commands
                .entity(entity)
                .insert(CliOutcome(Err("--server is required".into())));
            continue;
        };
        let active_profile = CliArgValue::from((invocation, "profile"))
            .0
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(vmux_profile::Profile::from)
            .unwrap_or_else(|| vmux_profile::Profile::from(()));
        let base_paths = vmux_profile::Paths::from(());
        let active_paths = vmux_profile::Paths::from((active_profile.clone(), base_paths.data));
        let cwd = CliArgOsValue::from((invocation, "cwd"))
            .0
            .map(PathBuf::from);
        let result = ResolvedConfigServers::try_from(&McpConfigLoader {
            config_dir: active_paths.config.clone(),
            profile_dir: PathBuf::from(vmux_profile::StateDirectory(&active_paths)),
            cwd,
        })
        .and_then(|ResolvedConfigServers(servers, workspace_root)| {
            servers
                .into_iter()
                .find(|candidate| candidate.id == server_id)
                .map(|server| (server, workspace_root))
                .ok_or_else(|| format!("MCP server not found: {server_id}"))
        })
        .map_err(McpProxyError::Resolve)
        .and_then(|(server, workspace_root)| {
            crate::Proxy::try_from((server, active_profile, active_paths, workspace_root))
        })
        .and_then(ProxyStdioOutcome::try_from)
        .map(|ProxyStdioOutcome| 0)
        .map_err(|error| error.to_string());
        commands.entity(entity).insert(CliOutcome(result));
    }
}
