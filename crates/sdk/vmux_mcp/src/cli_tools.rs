use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_feature::manifest::FeaturePlugin;

use vmux_tool::storage::ReadSpec;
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
            FeaturePlugin::new(crate::Feature::MANIFEST),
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
    CompleteCommands,
    CompleteMcp,
}

#[derive(Component)]
struct PendingToolStatus;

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
struct PendingToolApply;

#[derive(Component)]
struct WaitingDotfiles;

#[derive(Component)]
struct WaitingAvailable;

#[derive(Component)]
struct WaitingAdoption;

#[derive(Component)]
struct WaitingPhysical;

#[derive(Component)]
struct PendingHomebrewImport(PathBuf);

#[derive(Component)]
struct PendingNpmImport(PathBuf);

#[derive(Component)]
struct WaitingNpm;

#[derive(Component)]
struct WaitingBrewfile;

#[derive(Component)]
struct PendingDotfileImport(Option<PathBuf>);

#[derive(Component)]
struct PendingDotfileAdopt {
    path: PathBuf,
    package: String,
}

#[derive(Component)]
struct PendingDotfileUnlink(String);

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
                    PendingToolStatus,
                    store.clone(),
                    StatusSource(store.clone()),
                    ReadSpec { retain_lease: true },
                ));
            }
            "tool.apply" => {
                entity.insert((PendingToolApply, store.clone()));
            }
            "tool.import.homebrew" => {
                if let Some(path) = vmux_ecs::cli::CliArgOsValue::from((invocation, "path")).0 {
                    entity.insert((PendingHomebrewImport(PathBuf::from(path)), store.clone()));
                } else {
                    entity.insert(CliOutcome(Err("Brewfile path is required".into())));
                }
            }
            "tool.import.npm" => {
                if let Some(path) = vmux_ecs::cli::CliArgOsValue::from((invocation, "path")).0 {
                    entity.insert((PendingNpmImport(PathBuf::from(path)), store.clone()));
                } else {
                    entity.insert(CliOutcome(Err("package.json path is required".into())));
                }
            }
            "tool.import.dotfiles" => {
                entity.insert((
                    PendingDotfileImport(
                        vmux_ecs::cli::CliArgOsValue::from((invocation, "path"))
                            .0
                            .map(PathBuf::from),
                    ),
                    store.clone(),
                ));
            }
            "tool.adopt" => {
                if let (Some(path), Some(package)) = (
                    vmux_ecs::cli::CliArgOsValue::from((invocation, "path")).0,
                    vmux_ecs::cli::CliArgValue::from((invocation, "package")).0,
                ) {
                    entity.insert((
                        PendingDotfileAdopt {
                            path: PathBuf::from(path),
                            package: package.to_string(),
                        },
                        store.clone(),
                    ));
                } else {
                    entity.insert(CliOutcome(Err(
                        "dotfile path and package are required".into()
                    )));
                }
            }
            "tool.unlink" => {
                if let Some(package) = vmux_ecs::cli::CliArgValue::from((invocation, "package")).0 {
                    entity.insert((PendingDotfileUnlink(package.to_string()), store.clone()));
                } else {
                    entity.insert(CliOutcome(Err("dotfile package is required".into())));
                }
            }
            _ => {}
        }
    }
}
