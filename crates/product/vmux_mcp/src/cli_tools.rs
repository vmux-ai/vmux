use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_feature::manifest::FeaturePlugin;

use vmux_tool::storage::ReadRequest;
use vmux_tool::{ToolRuntimePlugin, ToolStore, ToolsManifest};

mod commands;
mod mcp_dispatch;
mod mcp_finish;
mod status;
#[cfg(test)]
mod tests;

pub struct ToolCliPlugin;

impl Plugin for ToolCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ToolRuntimePlugin,
            vmux_tool::HomebrewToolPlugin,
            vmux_tool::NpmToolPlugin,
            crate::dotfiles::DotfileToolPlugin,
            crate::apply::ApplyPlugin,
            crate::McpRegistryPlugin,
        ))
        .add_plugins((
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
