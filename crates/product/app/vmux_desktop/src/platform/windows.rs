use std::env::{self, consts};
use std::path::Path;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_winit::WINIT_WINDOWS;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_cef::prelude::early_exit_if_subprocess;
use vmux_window::dialog::{DialogButtons, DialogLevel, MessageDialogOutcome, MessageDialogSpec};

use crate::launch::{AppIdentityConfig, CefLayoutQuery, CefRuntimeLayout, DesktopRuntimeConfig};
use crate::platform::{
    AfterPanicHook, BeforePanicHook, DesktopEnvConfig, MediaPermissionPromptOutcome,
    MediaPermissionPromptRequest, ProcessDesktopEnv, WindowAppId, WindowFocused,
};

pub(crate) use menu::WindowsMenuPlugin;
pub(crate) use runtime::WindowsRuntimePlugin;

mod menu;
mod runtime;

const SW_SHOW: i32 = 5;
const SW_RESTORE: i32 = 9;

#[link(name = "user32")]
unsafe extern "system" {
    fn IsIconic(hwnd: isize) -> i32;

    fn ShowWindow(hwnd: isize, cmd_show: i32) -> i32;

    fn SetForegroundWindow(hwnd: isize) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
}

pub(crate) const MIN_FOREGROUND_CEF_WAKE_INTERVAL: Duration = Duration::from_nanos(33_333_333);
pub(crate) const STARTS_HIDDEN_FOR_NATIVE_GLASS: bool = false;

impl From<()> for BeforePanicHook {
    fn from((): ()) -> Self {
        let identity = AppIdentityConfig {
            override_id: DesktopEnvConfig::from(()).app_id,
            profile_id: None,
        };
        let wide = Vec::<u16>::from(&identity);
        unsafe {
            let _ = SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
        }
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
        None
    }
}

impl From<Entity> for WindowFocused {
    fn from(window_entity: Entity) -> Self {
        Self(WINIT_WINDOWS.with_borrow(|native| {
            let Some(winit_window) = native.get_window(window_entity) else {
                return false;
            };
            winit_window.set_minimized(false);
            if let Ok(handle) = winit_window.window_handle()
                && let RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                let hwnd = win32.hwnd.get();
                unsafe {
                    let cmd = if IsIconic(hwnd) != 0 {
                        SW_RESTORE
                    } else {
                        SW_SHOW
                    };
                    let _ = ShowWindow(hwnd, cmd);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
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
    let wide = Vec::<u16>::from(&identity);
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
    }
    let query = CefLayoutQuery {
        exe_path: env::current_exe().ok(),
        cef_path_env: env.cef_path.clone(),
        local_app_data: env.local_app_data.clone(),
        home: env.home_dir.clone(),
        arch: consts::ARCH.to_string(),
        ..Default::default()
    };
    let layout = CefRuntimeLayout::from((&query, "windows", Path::is_file));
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
        "windows desktop platform initialized"
    );
}
