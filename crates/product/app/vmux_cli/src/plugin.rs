use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
#[cfg(feature = "dx")]
use vmux_dx::ci::CiWorkflowPlugin;
#[cfg(feature = "dx")]
use vmux_dx::package::PackageWorkflowPlugin;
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
            PackageWorkflowPlugin,
            CiWorkflowPlugin,
            crate::ProductDxPlugin,
        ));
        #[cfg(feature = "demo")]
        app.add_plugins(crate::DemoDxPlugin);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn fail_update() -> vmux_ecs::EcsResult {
        Err(vmux_ecs::BevyError::warning("recoverable cli failure"))
    }

    #[test]
    fn cli_plugin_installs_error_handler_and_handles_fallible_system() {
        vmux_ecs::TokioRuntime::new().handle.block_on(async {
            let mut app = App::new();
            app.add_plugins(CliPlugin).add_systems(Update, fail_update);
            app.update();

            assert!(app.is_plugin_added::<vmux_ecs::ErrorHandlerPlugin>());
            assert!(
                app.world()
                    .contains_resource::<vmux_ecs::FallbackErrorHandler>()
            );
        });
    }
}
