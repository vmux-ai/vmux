use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_feature::manifest::FeaturePlugin;

use crate::storage::{ReadRequest, StoragePlugin};
use crate::{ToolRuntimePlugin, ToolStore, ToolsManifest};

mod commands;
mod mcp_dispatch;
mod mcp_finish;
mod status;
#[cfg(test)]
mod tests;

pub struct ToolCliPlugin;

impl Plugin for ToolCliPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<StoragePlugin>() {
            app.add_plugins(StoragePlugin);
        }
        if !app.is_plugin_added::<ToolRuntimePlugin>() {
            app.add_plugins(ToolRuntimePlugin);
        }
        if !app.is_plugin_added::<crate::homebrew::HomebrewToolPlugin>() {
            app.add_plugins(crate::homebrew::HomebrewToolPlugin);
        }
        if !app.is_plugin_added::<crate::npm::NpmToolPlugin>() {
            app.add_plugins(crate::npm::NpmToolPlugin);
        }
        if !app.is_plugin_added::<crate::dotfiles::DotfileToolPlugin>() {
            app.add_plugins(crate::dotfiles::DotfileToolPlugin);
        }
        app.add_plugins((
            FeaturePlugin::<crate::Feature>::default(),
            mcp_dispatch::McpDispatchPlugin,
            status::StatusCliPlugin,
            commands::CommandCliPlugin,
            mcp_finish::McpFinishPlugin,
        ))
        .configure_sets(
            Update,
            (
                Stage::Route,
                Stage::RouteMcp,
                Stage::Status,
                Stage::Execute,
                Stage::CompleteCommands,
                Stage::CompleteMcp,
            )
                .chain(),
        )
        .add_systems(Update, route.in_set(Stage::Route));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Stage {
    Route,
    RouteMcp,
    Status,
    Execute,
    CompleteCommands,
    CompleteMcp,
}

#[derive(Component)]
struct ToolStatusRequest;

#[derive(Component)]
struct StatusSource(ToolStore);

#[derive(Component)]
struct StatusSnapshot(ToolsManifest);

#[derive(Component)]
struct StatusDiscovery;

#[derive(Component)]
struct StatusPlan;

#[derive(Component)]
struct Reported;

#[derive(Component)]
struct StatusCancelled;

#[derive(Component)]
struct ToolApplyRequest;

#[derive(Component)]
struct WaitingDotfiles;

#[derive(Component)]
struct WaitingAvailable;

#[derive(Component)]
struct WaitingAdoption;

#[derive(Component)]
struct WaitingPhysical;

#[derive(Component)]
struct HomebrewImportRequest(PathBuf);

#[derive(Component)]
struct NpmImportRequest(PathBuf);

#[derive(Component)]
struct WaitingNpm;

#[derive(Component)]
struct WaitingBrewfile;

#[derive(Component)]
struct DotfileImportRequest(Option<PathBuf>);

#[derive(Component)]
struct DotfileAdoptRequest {
    path: PathBuf,
    package: String,
}

#[derive(Component)]
struct DotfileUnlinkRequest(String);

#[derive(Component)]
struct WaitingMcpList;

#[derive(Component)]
struct WaitingMcpTrust {
    id: String,
    trust_path: PathBuf,
}

#[derive(Component)]
struct WaitingMcpMutation;

#[derive(Component)]
struct WaitingMcpAuth {
    id: String,
    profile: vmux_profile::Profile,
    paths: vmux_profile::ProfilePaths,
}

#[derive(Component)]
struct WaitingMcpDoctor {
    home: PathBuf,
    profile: vmux_profile::Profile,
    paths: vmux_profile::ProfilePaths,
}

#[derive(Component)]
struct WaitingMcpSync {
    agent: crate::McpSyncAgent,
    home: PathBuf,
    profile_name: String,
    cwd: Option<PathBuf>,
    dry_run: bool,
}

#[derive(Component)]
struct McpCliTarget;

struct McpCliInvocation<'a>(&'a CliInvocation);

impl McpCliInvocation<'_> {
    fn target_path(&self, store: &ToolStore) -> PathBuf {
        if let Some(dir) = vmux_ecs::cli::CliInvocationOps(self.0).value_os("local") {
            let root = crate::McpWorkspaceRoot::resolve(&PathBuf::from(dir))
                .map(|workspace| workspace.primary_root)
                .unwrap_or_else(|| PathBuf::from(dir));
            return root.join(".vmux").join("mcp.local.ron");
        }
        if let Some(dir) = vmux_ecs::cli::CliInvocationOps(self.0).value_os("project") {
            let root = crate::McpWorkspaceRoot::resolve(&PathBuf::from(dir))
                .map(|workspace| workspace.checkout_root)
                .unwrap_or_else(|| PathBuf::from(dir));
            return root.join(".vmux").join("mcp.ron");
        }
        crate::ToolStoreOps(store).mcp_config_path()
    }

    fn build_spec(&self) -> Result<crate::McpServerSpec, String> {
        if let Some(command) = vmux_ecs::cli::CliInvocationOps(self.0).value("command") {
            let args = vmux_ecs::cli::CliInvocationOps(self.0)
                .value("args")
                .map(|raw| raw.split_whitespace().map(str::to_string).collect())
                .unwrap_or_default();
            let cwd = vmux_ecs::cli::CliInvocationOps(self.0)
                .value("cwd")
                .map(str::to_string);
            return Ok(crate::McpServerSpec::Stdio {
                command: command.to_string(),
                args,
                env: Default::default(),
                cwd,
                enabled: true,
                agents: Vec::new(),
                disclosure: crate::McpDisclosure::Compact,
            });
        }
        if let Some(url) = vmux_ecs::cli::CliInvocationOps(self.0).value("url") {
            let bearer = vmux_ecs::cli::CliInvocationOps(self.0)
                .value("bearer_env")
                .map(str::to_string);
            let auth = if vmux_ecs::cli::CliInvocationOps(self.0).flag("oauth") {
                let scopes = vmux_ecs::cli::CliInvocationOps(self.0)
                    .value("scopes")
                    .map(|raw| raw.split_whitespace().map(str::to_string).collect())
                    .unwrap_or_default();
                crate::McpAuthSpec::OAuth { scopes }
            } else {
                crate::McpAuthSpec::None
            };
            let transport = vmux_ecs::cli::CliInvocationOps(self.0)
                .value("transport")
                .unwrap_or("http")
                .to_ascii_lowercase();
            return match transport.as_str() {
                "sse" => Ok(crate::McpServerSpec::Sse {
                    url: url.to_string(),
                    headers: Default::default(),
                    header_env: Default::default(),
                    bearer_token_env_var: bearer,
                    auth,
                    enabled: true,
                    agents: Vec::new(),
                    disclosure: crate::McpDisclosure::Compact,
                }),
                "http" => Ok(crate::McpServerSpec::Http {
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

fn route(
    invocations: Query<(Entity, &CliInvocation, Option<&ToolStore>), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation, store) in &invocations {
        let store = store.cloned().unwrap_or_else(ToolStore::current);
        let mut entity = commands.entity(entity);
        match invocation.command.as_str() {
            "tool.status" => {
                entity.insert((
                    ToolStatusRequest,
                    store.clone(),
                    StatusSource(store.clone()),
                    ReadRequest { retain_lease: true },
                ));
            }
            "tool.apply" => {
                entity.insert((ToolApplyRequest, store.clone()));
            }
            "tool.import.homebrew" => {
                if let Some(path) = vmux_ecs::cli::CliInvocationOps(invocation).value_os("path") {
                    entity.insert((HomebrewImportRequest(PathBuf::from(path)), store.clone()));
                } else {
                    entity.insert(CliResult(Err("Brewfile path is required".into())));
                }
            }
            "tool.import.npm" => {
                if let Some(path) = vmux_ecs::cli::CliInvocationOps(invocation).value_os("path") {
                    entity.insert((NpmImportRequest(PathBuf::from(path)), store.clone()));
                } else {
                    entity.insert(CliResult(Err("package.json path is required".into())));
                }
            }
            "tool.import.dotfiles" => {
                entity.insert((
                    DotfileImportRequest(
                        vmux_ecs::cli::CliInvocationOps(invocation)
                            .value_os("path")
                            .map(PathBuf::from),
                    ),
                    store.clone(),
                ));
            }
            "tool.adopt" => {
                if let (Some(path), Some(package)) = (
                    vmux_ecs::cli::CliInvocationOps(invocation).value_os("path"),
                    vmux_ecs::cli::CliInvocationOps(invocation).value("package"),
                ) {
                    entity.insert((
                        DotfileAdoptRequest {
                            path: PathBuf::from(path),
                            package: package.to_string(),
                        },
                        store.clone(),
                    ));
                } else {
                    entity.insert(CliResult(Err(
                        "dotfile path and package are required".into()
                    )));
                }
            }
            "tool.unlink" => {
                if let Some(package) = vmux_ecs::cli::CliInvocationOps(invocation).value("package")
                {
                    entity.insert((DotfileUnlinkRequest(package.to_string()), store.clone()));
                } else {
                    entity.insert(CliResult(Err("dotfile package is required".into())));
                }
            }
            _ => {}
        }
    }
}
