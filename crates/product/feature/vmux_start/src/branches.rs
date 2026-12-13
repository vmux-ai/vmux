use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bridge::{DiscoveryOutput, RefsOutput, RegistrationsOutput};
use lifecycle::BranchLifecyclePlugin;
use pipeline::BranchPipelinePlugin;
use vmux_api::command_bar::StartBranchesRequest;
use vmux_ecs::{IoTaskPlugin, IoTaskSet, UiIpcEventPlugin};
use vmux_git::GitRuntime;

mod bridge;
mod lifecycle;
mod pipeline;
#[cfg(test)]
mod tests;

pub(crate) struct BranchesPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum BranchPhase {
    Retire,
    Materialize,
    Publish,
    Dispatch,
}

impl Plugin for BranchesPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_ecs::OperationPlugin>() {
            app.add_plugins(vmux_ecs::OperationPlugin);
        }
        app.add_plugins(vmux_runner::WinitWakePlugin)
            .init_resource::<GitRuntime>()
            .add_plugins((
                UiIpcEventPlugin::<(StartBranchesRequest,)>::default(),
                IoTaskPlugin::<(DiscoveryOutput, RefsOutput, RegistrationsOutput)>::default(),
                BranchLifecyclePlugin,
                BranchPipelinePlugin,
            ))
            .configure_sets(
                Update,
                (
                    BranchPhase::Retire,
                    BranchPhase::Materialize,
                    BranchPhase::Publish,
                    BranchPhase::Dispatch,
                )
                    .chain()
                    .after(IoTaskSet::all()),
            );
    }
}
