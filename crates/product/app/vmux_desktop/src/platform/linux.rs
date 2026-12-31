use std::env::{self, consts};
use std::path::Path;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::prelude::*;
use bevy_winit::{EventLoopProxyWrapper, WINIT_WINDOWS, WinitUserEvent};
use vmux_cef::prelude::early_exit_if_subprocess;
use vmux_window::dialog::{DialogButtons, DialogLevel, MessageDialogOutcome, MessageDialogSpec};

use crate::launch::{AppIdentityConfig, CefLayoutQuery, CefRuntimeLayout, DesktopRuntimeConfig};
use crate::platform::{
    AfterPanicHook, BeforePanicHook, DesktopEnvConfig, MediaPermissionPromptOutcome,
    MediaPermissionPromptRequest, ProcessDesktopEnv, WindowAppId, WindowFocused,
};

pub(crate) const MIN_FOREGROUND_CEF_WAKE_INTERVAL: Duration = Duration::from_nanos(33_333_333);
pub(crate) const STARTS_HIDDEN_FOR_NATIVE_GLASS: bool = false;

impl From<()> for BeforePanicHook {
    fn from((): ()) -> Self {
        Self
    }
}

impl From<()> for AfterPanicHook {
    fn from((): ()) -> Self {
        early_exit_if_subprocess();
        Self
    }
}

impl From<()> for DesktopEnvConfig {
    fn from((): ()) -> Self {
        Self::from(ProcessDesktopEnv(env::vars().collect()))
    }
}

impl From<WindowAppId> for Option<String> {
    fn from(_: WindowAppId) -> Self {
        let identity = AppIdentityConfig {
            override_id: DesktopEnvConfig::from(()).app_id,
            profile_id: None,
        };
        Some(String::from(&identity))
    }
}

impl From<Entity> for WindowFocused {
    fn from(window_entity: Entity) -> Self {
        Self(WINIT_WINDOWS.with_borrow(|native| {
            let Some(winit_window) = native.get_window(window_entity) else {
                return false;
            };
            winit_window.set_minimized(false);
            winit_window.focus_window();
            true
        }))
    }
}

impl From<MediaPermissionPromptRequest<'_>> for MediaPermissionPromptOutcome {
    fn from(request: MediaPermissionPromptRequest<'_>) -> Self {
        let _ = (request.allow_label, request.block_label, request.symbol);
        let dialog = MessageDialogSpec {
            title: request.title.into(),
            description: request.description.into(),
            level: DialogLevel::Info,
            buttons: DialogButtons::YesNo,
        };
        Self(Some(MessageDialogOutcome::from(dialog).0))
    }
}

pub struct DesktopPlatformPlugin;

impl Plugin for DesktopPlatformPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<DesktopEnvConfig>() {
            app.insert_resource(DesktopEnvConfig::from(()));
        }
        app.add_message::<AppExit>()
            .add_systems(Startup, (configure, ApplyDeferred, log_runtime).chain())
            .add_systems(Update, sync_window_app_id)
            .add_systems(Last, wake_on_exit.run_if(on_message::<AppExit>));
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
    let query = CefLayoutQuery {
        exe_path: env::current_exe().ok(),
        cef_path_env: env.cef_path.clone(),
        ld_library_path: env.ld_library_path.clone(),
        xdg_data_home: env.xdg_data_home.clone(),
        home: env.home_dir.clone(),
        arch: consts::ARCH.to_string(),
        ..Default::default()
    };
    let layout = CefRuntimeLayout::from((&query, "linux", Path::is_file));
    let config = DesktopRuntimeConfig {
        app_id: String::from(&identity),
        cef_runtime_dir: layout.runtime_dir,
        cef_subprocess_exe: layout.subprocess_exe,
        cef_library_search_paths: layout.library_search_paths,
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
        cef_subprocess_exe = ?config.cef_subprocess_exe,
        "linux desktop platform initialized"
    );
}

fn sync_window_app_id(
    configs: Query<&DesktopRuntimeConfig>,
    mut windows: Query<&mut Window, Added<Window>>,
) {
    let Some(config) = configs.iter().next() else {
        return;
    };
    for mut window in &mut windows {
        if window.name.is_none() {
            window.name = Some(config.app_id.clone());
        }
    }
}

fn wake_on_exit(proxy: Option<Res<EventLoopProxyWrapper>>) {
    if let Some(proxy) = proxy {
        let _ = (**proxy).send_event(WinitUserEvent::WakeUp);
    }
}
