use bevy::prelude::*;

use crate::launch::{AppIdentityConfig, DesktopRuntimeConfig};

pub struct DesktopPlatformPlugin;

impl Plugin for DesktopPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, (configure, ApplyDeferred, log_runtime).chain());
    }
}

fn configure(mut commands: Commands) {
    let identity = AppIdentityConfig {
        override_id: std::env::var("VMUX_APP_ID").ok(),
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
