use bevy::prelude::*;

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

fn configure(env: Res<DesktopEnvConfig>, mut commands: Commands) {
    let identity = AppIdentityConfig {
        override_id: env.app_id.clone(),
        profile_id: None,
    };
    commands.insert_resource(DesktopRuntimeConfig {
        app_id: identity.linux_app_id(),
        ..Default::default()
    });
}

fn log_runtime(config: Res<DesktopRuntimeConfig>) {
    bevy::log::debug!(
        app_id = %config.app_id,
        cef_runtime_dir = ?config.cef_runtime_dir,
        "fallback desktop platform initialized"
    );
}
