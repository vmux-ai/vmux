use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use crate::launch::{AppIdentityConfig, CefLayoutQuery, DesktopRuntimeConfig};
use crate::platform::{DesktopEnvConfig, DesktopPlatform, Host};

#[cfg(feature = "native-glass")]
#[derive(Component, Clone, Default)]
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

fn configure(
    env: Res<DesktopEnvConfig>,
    existing: Query<Entity, With<DesktopRuntimeConfig>>,
    mut commands: Commands,
) {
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
    let config = DesktopRuntimeConfig {
        app_id,
        cef_runtime_dir: layout.runtime_dir,
        cef_subprocess_exe: layout.subprocess_exe,
        cef_library_search_paths: layout.library_search_paths,
    };
    let entity = if let Some(entity) = existing.iter().next() {
        commands.entity(entity).insert(config);
        entity
    } else {
        commands.spawn((Name::new("Desktop runtime"), config)).id()
    };
    #[cfg(feature = "native-glass")]
    commands
        .entity(entity)
        .insert(BackgroundWallpaper(env.background_wallpaper.clone()));
}

fn log_runtime(configs: Query<&DesktopRuntimeConfig>) {
    let Ok(config) = configs.single() else {
        return;
    };
    bevy_log::debug!(
        app_id = %config.app_id,
        cef_runtime_dir = ?config.cef_runtime_dir,
        "macos desktop platform initialized"
    );
}
