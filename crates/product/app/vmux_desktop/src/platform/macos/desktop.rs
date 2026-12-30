use std::env::{self, consts};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use crate::launch::{AppIdentityConfig, CefLayoutQuery, CefRuntimeLayout, DesktopRuntimeConfig};
use crate::platform::DesktopEnvConfig;

#[cfg(feature = "native-glass")]
#[derive(Component, Clone, Default)]
pub(super) struct BackgroundWallpaper(pub(super) Option<String>);

pub struct DesktopPlatformPlugin;

impl Plugin for DesktopPlatformPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<DesktopEnvConfig>() {
            app.insert_resource(DesktopEnvConfig::from(()));
        }
        app.add_systems(Startup, (configure, ApplyDeferred, log_runtime).chain());
    }
}

fn configure(
    env: Res<DesktopEnvConfig>,
    existing: Query<Entity, With<DesktopRuntimeConfig>>,
    mut commands: Commands,
) {
    let layout = CefRuntimeLayout::from(&CefLayoutQuery {
        exe_path: env::current_exe().ok(),
        cef_path_env: env.cef_path.clone(),
        arch: consts::ARCH.to_string(),
        ..Default::default()
    });
    let app_id = String::from(&AppIdentityConfig {
        override_id: env.app_id.clone(),
        profile_id: None,
    });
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
