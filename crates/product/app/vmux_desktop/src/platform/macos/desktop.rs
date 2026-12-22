use bevy::prelude::*;

use crate::launch::{AppIdentityConfig, CefLayoutQuery, DesktopRuntimeConfig};

pub struct DesktopPlatformPlugin;

impl Plugin for DesktopPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, (configure, ApplyDeferred, log_runtime).chain());
    }
}

fn configure(mut commands: Commands) {
    let layout = CefLayoutQuery {
        exe_path: std::env::current_exe().ok(),
        cef_path_env: std::env::var("CEF_PATH").ok(),
        arch: std::env::consts::ARCH.to_string(),
        ..Default::default()
    }
    .resolve_macos();
    let app_id = AppIdentityConfig {
        override_id: std::env::var("VMUX_APP_ID").ok(),
        profile_id: None,
    }
    .linux_app_id();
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
