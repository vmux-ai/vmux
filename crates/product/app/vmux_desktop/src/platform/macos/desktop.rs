use bevy::prelude::*;

use crate::launch::{AppIdentityConfig, CefLayoutQuery, DesktopRuntimeConfig};
use crate::platform::{DesktopEnvConfig, DesktopPlatform, Host};

#[cfg(feature = "native-glass")]
#[derive(Resource, Clone, Default)]
pub(super) struct BackgroundWallpaper(pub(super) Option<String>);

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
    let layout = CefLayoutQuery {
        exe_path: std::env::current_exe().ok(),
        cef_path_env: env.cef_path.clone(),
        arch: std::env::consts::ARCH.to_string(),
        ..Default::default()
    }
    .resolve_macos();
    let app_id = AppIdentityConfig {
        override_id: env.app_id.clone(),
        profile_id: None,
    }
    .linux_app_id();
    #[cfg(feature = "native-glass")]
    commands.insert_resource(BackgroundWallpaper(env.background_wallpaper.clone()));
    commands.insert_resource(DesktopRuntimeConfig {
        app_id,
        cef_runtime_dir: layout.runtime_dir,
        cef_subprocess_exe: layout.subprocess_exe,
        cef_library_search_paths: layout.library_search_paths,
    });
}

fn log_runtime(config: Res<DesktopRuntimeConfig>) {
    bevy::log::debug!(
        app_id = %config.app_id,
        cef_runtime_dir = ?config.cef_runtime_dir,
        "macos desktop platform initialized"
    );
}
