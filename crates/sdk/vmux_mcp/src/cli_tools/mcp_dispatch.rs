use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliOutcome};

use super::{
    McpCliTarget, Stage, WaitingMcpAuth, WaitingMcpDoctor, WaitingMcpList, WaitingMcpMutation,
    WaitingMcpSync, WaitingMcpTrust,
};
use vmux_tool::ToolStore;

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
    invocations: Query<(Entity, &CliInvocation, Option<&ToolStore>), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation, store) in &invocations {
        let store = store.cloned().unwrap_or_else(ToolStore::current);
        let profile_dir = vmux_profile::ProfilePaths::current().profile();
        let mut target = commands.entity(entity);
        match invocation.command.as_str() {
            "tool.mcp.list" => {
                let cwd = vmux_ecs::cli::CliArgOsValue::from((invocation, "cwd"))
                    .0
                    .map(PathBuf::from)
                    .or_else(|| std::env::current_dir().ok());
                target.insert((
                    WaitingMcpList,
                    crate::PendingMcpResolve {
                        config_dir: store.paths.config_dir().to_path_buf(),
                        profile_dir,
                        cwd,
                        agent_id: None,
                        env: Vec::new(),
                    },
                ));
            }
            "tool.mcp.trust" => {
                let Some(id) = vmux_ecs::cli::CliArgValue::from((invocation, "id")).0 else {
                    target.insert(CliOutcome(Err("MCP server ID is required".into())));
                    continue;
                };
                let cwd = vmux_ecs::cli::CliArgOsValue::from((invocation, "cwd"))
                    .0
                    .map(PathBuf::from)
                    .or_else(|| std::env::current_dir().ok());
                target.insert((
                    WaitingMcpTrust {
                        id: id.to_string(),
                        trust_path: profile_dir.join("mcp-trust.ron"),
                    },
                    crate::PendingMcpResolve {
                        config_dir: store.paths.config_dir().to_path_buf(),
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

impl TryFrom<&CliInvocation> for crate::McpServerSpec {
    type Error = String;

    fn try_from(invocation: &CliInvocation) -> Result<Self, Self::Error> {
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let flag = |id: &str| vmux_ecs::cli::CliFlag::from((invocation, id)).0;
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
                disclosure: crate::McpDisclosure::Compact,
            });
        }
        if let Some(url) = value("url") {
            let bearer = value("bearer_env").map(str::to_string);
            let auth = if flag("oauth") {
                let scopes = value("scopes")
                    .map(|raw| raw.split_whitespace().map(str::to_string).collect())
                    .unwrap_or_default();
                crate::McpAuthSpec::OAuth { scopes }
            } else {
                crate::McpAuthSpec::None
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
                    disclosure: crate::McpDisclosure::Compact,
                }),
                "http" => Ok(Self::Http {
                    url: url.to_string(),
                    headers: Default::default(),
                    header_env: Default::default(),
                    bearer_token_env_var: bearer,
                    auth,
                    enabled: true,
                    agents: Vec::new(),
                    disclosure: crate::McpDisclosure::Compact,
                }),
                other => Err(format!("unsupported MCP transport: {other}")),
            };
        }
        Err("either --command or --url is required".to_string())
    }
}

fn route_write(
    invocations: Query<(Entity, &CliInvocation, Option<&ToolStore>), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation, store) in &invocations {
        let store = store.cloned().unwrap_or_else(ToolStore::current);
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let value_os = |id: &str| vmux_ecs::cli::CliArgOsValue::from((invocation, id)).0;
        let target_path = if let Some(dir) = value_os("local") {
            crate::McpWorkspaceRoot::resolve(&PathBuf::from(dir))
                .map(|workspace| workspace.primary_root)
                .unwrap_or_else(|| PathBuf::from(dir))
                .join(".vmux")
                .join("mcp.local.ron")
        } else if let Some(dir) = value_os("project") {
            crate::McpWorkspaceRoot::resolve(&PathBuf::from(dir))
                .map(|workspace| workspace.checkout_root)
                .unwrap_or_else(|| PathBuf::from(dir))
                .join(".vmux")
                .join("mcp.ron")
        } else {
            store.paths.config_dir().join("mcp.ron")
        };
        let mut target = commands.entity(entity);
        match invocation.command.as_str() {
            "tool.mcp.add" => {
                let Some(id) = value("id") else {
                    target.insert(CliOutcome(Err("MCP server ID is required".into())));
                    continue;
                };
                match crate::McpServerSpec::try_from(invocation) {
                    Ok(spec) => {
                        target.insert((
                            WaitingMcpMutation,
                            McpCliTarget,
                            crate::McpSaveEntry {
                                path: target_path,
                                id: id.to_string(),
                                entry: crate::McpServerOverride::Define(spec),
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
                    crate::McpDeleteEntry {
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
                    crate::McpServerOverride::Enable
                } else {
                    crate::McpServerOverride::Disable
                };
                let verb = if enable { "enabled" } else { "disabled" };
                target.insert((
                    WaitingMcpMutation,
                    McpCliTarget,
                    crate::McpSaveEntry {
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
    invocations: Query<(Entity, &CliInvocation, Option<&ToolStore>), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation, store) in &invocations {
        let store = store.cloned().unwrap_or_else(ToolStore::current);
        let paths = vmux_profile::ProfilePaths::current();
        let profile = vmux_profile::Profile::current();
        let profile_dir = paths.profile();
        let mut target = commands.entity(entity);
        match invocation.command.as_str() {
            "tool.mcp.auth" => {
                let Some(id) = vmux_ecs::cli::CliArgValue::from((invocation, "id")).0 else {
                    target.insert(CliOutcome(Err("MCP server ID is required".into())));
                    continue;
                };
                let cwd = vmux_ecs::cli::CliArgOsValue::from((invocation, "cwd"))
                    .0
                    .map(PathBuf::from)
                    .or_else(|| std::env::current_dir().ok());
                target.insert((
                    WaitingMcpAuth {
                        id: id.to_string(),
                        profile,
                        paths,
                    },
                    crate::PendingMcpResolve {
                        config_dir: store.paths.config_dir().to_path_buf(),
                        profile_dir,
                        cwd,
                        agent_id: None,
                        env: Vec::new(),
                    },
                ));
            }
            "tool.mcp.logout" => {
                let Some(id) = vmux_ecs::cli::CliArgValue::from((invocation, "id")).0 else {
                    target.insert(CliOutcome(Err("MCP server ID is required".into())));
                    continue;
                };
                let result = crate::McpOauthFlow::for_profile(profile, paths)
                    .and_then(|flow| flow.logout(id))
                    .map(|()| {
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
    invocations: Query<(Entity, &CliInvocation, Option<&ToolStore>), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation, store) in &invocations {
        let store = store.cloned().unwrap_or_else(ToolStore::current);
        let paths = vmux_profile::ProfilePaths::current();
        let profile = vmux_profile::Profile::current();
        let profile_dir = paths.profile();
        let profile_name = profile.id().to_string();
        let mut target = commands.entity(entity);
        match invocation.command.as_str() {
            "tool.mcp.doctor" => {
                let cwd = vmux_ecs::cli::CliArgOsValue::from((invocation, "cwd"))
                    .0
                    .map(PathBuf::from)
                    .or_else(|| std::env::current_dir().ok());
                target.insert((
                    WaitingMcpDoctor {
                        home: store.paths.home().to_path_buf(),
                        profile,
                        paths,
                    },
                    crate::PendingMcpResolve {
                        config_dir: store.paths.config_dir().to_path_buf(),
                        profile_dir,
                        cwd,
                        agent_id: None,
                        env: Vec::new(),
                    },
                ));
            }
            "tool.mcp.sync" => {
                let Some(agent_raw) = vmux_ecs::cli::CliArgValue::from((invocation, "agent")).0
                else {
                    target.insert(CliOutcome(Err("--agent is required".into())));
                    continue;
                };
                let agent = match crate::McpSyncAgent::parse(agent_raw) {
                    Ok(agent) => agent,
                    Err(error) => {
                        target.insert(CliOutcome(Err(error.to_string())));
                        continue;
                    }
                };
                let cwd = vmux_ecs::cli::CliArgOsValue::from((invocation, "cwd"))
                    .0
                    .map(PathBuf::from);
                target.insert((
                    WaitingMcpSync {
                        agent,
                        home: store.paths.home().to_path_buf(),
                        profile_name,
                        cwd: cwd.clone(),
                        dry_run: vmux_ecs::cli::CliFlag::from((invocation, "dry_run")).0,
                    },
                    crate::PendingMcpResolve {
                        config_dir: store.paths.config_dir().to_path_buf(),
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
        let Some(server_id) = vmux_ecs::cli::CliArgValue::from((invocation, "server")).0 else {
            commands
                .entity(entity)
                .insert(CliOutcome(Err("--server is required".into())));
            continue;
        };
        let active_profile = vmux_ecs::cli::CliArgValue::from((invocation, "profile"))
            .0
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(vmux_profile::Profile::named)
            .unwrap_or_else(vmux_profile::Profile::current);
        let base_paths = vmux_profile::ProfilePaths::current();
        let active_paths =
            vmux_profile::ProfilePaths::at(active_profile.clone(), base_paths.shared_data());
        let cwd = vmux_ecs::cli::CliArgOsValue::from((invocation, "cwd"))
            .0
            .map(PathBuf::from);
        let result = crate::McpProxy::resolve_server(
            &active_paths.config(),
            &active_paths.profile(),
            cwd.as_deref(),
            server_id,
        )
        .and_then(|(server, workspace_root)| {
            crate::McpProxy::new(server, active_profile, active_paths, workspace_root)
        })
        .and_then(crate::McpProxy::run_stdio)
        .map(|()| 0)
        .map_err(|error| error.to_string());
        commands.entity(entity).insert(CliOutcome(result));
    }
}
