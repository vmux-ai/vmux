use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_feature::manifest::FeaturePlugin;

use crate::command::CliRuntimePlugin;
use crate::platform::{CliPlatform, Platform};

#[vmux_feature::manifest]
pub(crate) struct Feature;

pub struct CliRuntime;

impl CliRuntime {
    pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
        vmux_ecs::TokioRuntime::new().handle.block_on(future)
    }
}

pub struct CliPlugin;

impl Plugin for CliPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::<Feature>::default(),
            vmux_app::VmuxPlugin::builder().cli().build(),
        ));
        #[cfg(feature = "dx")]
        app.add_plugins((vmux_dx::DxPlugin, crate::ProductDxPlugin));
        app.add_plugins((
            crate::agent::AgentCliPlugin,
            crate::flags::FlagsCliPlugin,
            vmux_tui::TuiPlugin,
            CliRuntimePlugin,
        ))
        .add_systems(Update, open);
    }
}

fn open(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if vmux_ecs::cli::CliInvocationOps(invocation).is("app.open") {
            let result = Platform::open_app();
            commands.entity(entity).insert(CliResult::from(result));
        }
    }
}
