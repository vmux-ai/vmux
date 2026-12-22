use std::time::Duration;

use bevy::prelude::*;
use bevy::winit::WINIT_WINDOWS;
use bevy_cef::prelude::early_exit_if_subprocess;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_window::dialog::{
    DialogButtons, DialogLevel, MessageDialogRequest, show_blocking_message,
};

use crate::launch::{AppIdentityConfig, CefLayoutQuery, DesktopRuntimeConfig};
use crate::platform::{DesktopEntry, DesktopPlatform};
use crate::window::DesktopWindow;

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

pub struct Host;

impl DesktopEntry for Host {
    fn before_panic_hook() {
        let identity = AppIdentityConfig {
            override_id: std::env::var("VMUX_APP_ID").ok(),
            profile_id: None,
        };
        let wide = identity.windows_aumid_wide();
        unsafe {
            let _ = SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
        }
    }

    fn after_panic_hook() {
        early_exit_if_subprocess();
    }
}

impl DesktopPlatform for Host {
    const MIN_FOREGROUND_CEF_WAKE_INTERVAL: Duration = Duration::from_nanos(33_333_333);
    const STARTS_HIDDEN_FOR_NATIVE_GLASS: bool = false;

    fn background_enabled() -> bool {
        DesktopWindow::background_enabled_for(std::env::var("VMUX_BACKGROUND").ok().as_deref())
    }

    fn window_app_id() -> Option<String> {
        None
    }

    fn focus_window(window_entity: Entity) -> bool {
        WINIT_WINDOWS.with_borrow(|native| {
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
        })
    }

    fn prompt_media_permission(
        title: &str,
        description: &str,
        _allow_label: &str,
        _block_label: &str,
        _symbol: &str,
    ) -> Option<bool> {
        let request = MessageDialogRequest::new(title, description)
            .level(DialogLevel::Info)
            .buttons(DialogButtons::YesNo);
        Some(show_blocking_message(request))
    }
}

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
    let wide = identity.windows_aumid_wide();
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
    }
    let query = CefLayoutQuery {
        exe_path: std::env::current_exe().ok(),
        cef_path_env: std::env::var("CEF_PATH").ok(),
        local_app_data: std::env::var("LOCALAPPDATA").ok(),
        home: std::env::var("USERPROFILE").ok(),
        arch: std::env::consts::ARCH.to_string(),
        ..Default::default()
    };
    let layout = query.resolve_windows(|path| path.is_file());
    commands.insert_resource(DesktopRuntimeConfig {
        app_id: identity.windows_aumid(),
        cef_runtime_dir: layout.runtime_dir,
        cef_subprocess_exe: layout.subprocess_exe,
        cef_library_search_paths: layout.library_search_paths,
    });
}

fn log_runtime(config: Res<DesktopRuntimeConfig>) {
    bevy::log::debug!(
        app_id = %config.app_id,
        cef_runtime_dir = ?config.cef_runtime_dir,
        cef_subprocess_exe = ?config.cef_subprocess_exe,
        "windows desktop platform initialized"
    );
}
