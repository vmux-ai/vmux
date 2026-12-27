use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use crate::launch::{AppIdentityConfig, DesktopRuntimeConfig};
use crate::platform::{DesktopEnvConfig, DesktopPlatform, Host};

pub struct DesktopPlatformPlugin;

impl Plugin for DesktopPlatformPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<DesktopEnvConfig>() {
            app.insert_resource(Host::read_env_config());
        }
        app.add_systems(Startup, (configure, ApplyDeferred, log_runtime).chain());
    }
}

fn configure(
    env: Res<DesktopEnvConfig>,
    existing: Query<Entity, With<DesktopRuntimeConfig>>,
    mut commands: Commands,
) {
    let identity = AppIdentityConfig {
        override_id: env.app_id.clone(),
        profile_id: None,
    };
    let config = DesktopRuntimeConfig {
        app_id: identity.linux_app_id(),
        ..Default::default()
    };
    if let Some(entity) = existing.iter().next() {
        commands.entity(entity).insert(config);
    } else {
        commands.spawn((Name::new("Desktop runtime"), config));
    }
}

fn log_runtime(configs: Query<&DesktopRuntimeConfig>) {
    let Ok(config) = configs.single() else {
        return;
    };
    bevy_log::debug!(
        app_id = %config.app_id,
        cef_runtime_dir = ?config.cef_runtime_dir,
        "fallback desktop platform initialized"
    );
}
