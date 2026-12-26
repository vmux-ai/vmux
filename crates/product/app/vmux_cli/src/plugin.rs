use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_feature::manifest::FeaturePlugin;

use crate::command::CliRuntimePlugin;
use crate::platform::{CliEnvConfig, CliPlatform, Platform};

#[vmux_feature::manifest]
pub(crate) struct Feature;

pub struct CliPlugin;

impl Plugin for CliPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<CliEnvConfig>() {
            app.insert_resource(Platform::read_env_config());
        }
        app.add_plugins((
            FeaturePlugin::new(Feature::MANIFEST),
            vmux_app::CliAppPlugins,
        ));
        #[cfg(feature = "dx")]
        app.add_plugins((
            vmux_dx::DxPlugin,
            vmux_package::PackageWorkflowPlugin,
            vmux_ci::CiWorkflowPlugin,
            crate::ProductDxPlugin,
        ));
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
    env_config: Res<CliEnvConfig>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command == "app.open" {
            let result = Platform::open_app(&env_config);
            commands.entity(entity).insert(CliOutcome::from(result));
        }
    }
}
