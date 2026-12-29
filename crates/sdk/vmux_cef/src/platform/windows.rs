use std::env;
#[cfg(feature = "browser-process")]
use std::fs;
use std::path::PathBuf;
#[cfg(feature = "browser-process")]
use std::process;
#[cfg(feature = "browser-process")]
use std::ptr;
#[cfg(feature = "browser-process")]
use std::sync::mpsc::Receiver;
#[cfg(feature = "browser-process")]
use std::thread;
#[cfg(feature = "browser-process")]
use std::time::Duration;

#[cfg(feature = "browser-process")]
use bevy_app::App;
#[cfg(feature = "browser-process")]
use cef::args::Args;
#[cfg(feature = "browser-process")]
use cef::{CommandLine, Settings, api_hash, execute_process, initialize, shutdown, sys};

#[cfg(feature = "browser-process")]
use crate::OsCryptKeyProvider;
#[cfg(feature = "browser-process")]
use crate::browser_process::{MessageLoopTimer, MessageLoopWake};
#[cfg(feature = "browser-process")]
use crate::render_process::app::RenderProcessAppBuilder;
#[cfg(feature = "browser-process")]
pub(crate) use surface::PlatformSurfaceState;

pub type PlatformCursorHandle = *mut cef_dll_sys::HICON__;

pub fn debug_chromium_embedded_framework_dir_path() -> PathBuf {
    env::home_dir()
        .unwrap_or_default()
        .join(".local")
        .join("share")
        .join("cef")
}

pub fn debug_chromium_libraries_path() -> PathBuf {
    debug_chromium_embedded_framework_dir_path()
}

pub fn debug_render_process_path() -> PathBuf {
    debug_chromium_libraries_path().join("bevy_cef_render_process.exe")
}

pub fn render_process_path() -> Option<PathBuf> {
    let exe_dir = env::current_exe().ok()?.parent()?.to_path_buf();
    let path = exe_dir.join("bevy_cef_render_process.exe");
    path.exists().then_some(path)
}

pub struct RenderLibraryGuard;

pub fn load_cef_render_library() -> RenderLibraryGuard {
    RenderLibraryGuard
}

#[cfg(feature = "browser-process")]
pub struct MessageLoopPumpController;

#[cfg(feature = "browser-process")]
pub fn stop_message_loop_pump(_: &mut MessageLoopPumpController) {}

#[cfg(feature = "browser-process")]
pub fn install_message_loop_pump(
    _: Receiver<MessageLoopTimer>,
    _: MessageLoopWake,
    _: f64,
) -> Option<MessageLoopPumpController> {
    None
}

#[cfg(feature = "browser-process")]
pub fn should_use_bevy_tick_pump() -> bool {
    true
}

#[cfg(feature = "browser-process")]
pub fn load_cef_browser_library(_: &mut App) {}

#[cfg(feature = "browser-process")]
pub fn configure_os_crypt(_: OsCryptKeyProvider) {}

#[cfg(feature = "browser-process")]
pub fn initialize_cef_platform(
    args: &Args,
    cef_app: &mut cef::App,
    root_cache_path: Option<&str>,
    locale: &str,
    accept_language_list: &str,
) {
    if let Some(path) = root_cache_path.filter(|p| !p.trim().is_empty()) {
        fs::create_dir_all(path)
            .unwrap_or_else(|e| panic!("failed to create root_cache_path directory '{path}': {e}"));
    }
    let render_process_binary = render_process_path();
    let subprocess_path: String = render_process_binary
        .as_deref()
        .and_then(|p| p.to_str())
        .unwrap_or_default()
        .into();
    let settings = Settings {
        browser_subprocess_path: subprocess_path.as_str().into(),
        no_sandbox: true as _,
        root_cache_path: root_cache_path.unwrap_or_default().into(),
        locale: locale.into(),
        accept_language_list: accept_language_list.into(),
        background_color: 0x00000000,
        windowless_rendering_enabled: true as _,
        external_message_pump: true as _,
        disable_signal_handlers: false as _,
        log_severity: cef::LogSeverity::DISABLE,
        ..Default::default()
    };
    assert_eq!(
        initialize(
            Some(args.as_main_args()),
            Some(&settings),
            Some(cef_app),
            ptr::null_mut(),
        ),
        1,
        "cef_initialize failed: root_cache_path={root_cache_path:?}, subprocess={subprocess_path:?}",
    );
}

#[cfg(feature = "browser-process")]
pub fn configure_child_process_command_line(_: &mut CommandLine) {}

#[cfg(feature = "browser-process")]
pub fn pump_shutdown_iteration() {
    cef::do_message_loop_work();
    thread::sleep(Duration::from_millis(1));
}

#[cfg(feature = "browser-process")]
pub fn finalize_cef_shutdown() {
    cef::do_message_loop_work();
    shutdown();
}

#[cfg(feature = "browser-process")]
pub fn early_exit_if_subprocess() {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();
    let mut app = cef::App::from(RenderProcessAppBuilder::default());
    let ret = execute_process(Some(args.as_main_args()), Some(&mut app), ptr::null_mut());
    if ret >= 0 {
        process::exit(ret);
    }
}

#[cfg(feature = "browser-process")]
pub(crate) mod surface {
    use std::cell::Cell;

    use bevy_math::Vec2;
    use cef::{BrowserHost, WindowInfo};
    use raw_window_handle::RawWindowHandle;

    #[derive(Default)]
    pub struct PlatformSurfaceState;

    pub(crate) fn browser_window_info(
        window_handle: Option<RawWindowHandle>,
        _: Vec2,
        _: bool,
        _: bool,
    ) -> WindowInfo {
        WindowInfo {
            windowless_rendering_enabled: true as _,
            external_begin_frame_enabled: false as _,
            parent_window: match window_handle {
                Some(RawWindowHandle::Win32(handle)) => cef_dll_sys::HWND(handle.hwnd.get() as _),
                _ => cef_dll_sys::HWND(ptr::null_mut()),
            },
            ..Default::default()
        }
    }

    pub(crate) fn init_surface_state(_: &BrowserHost, _: bool, _: bool) -> PlatformSurfaceState {
        PlatformSurfaceState
    }

    pub(crate) fn windowed_view_ready(_: &BrowserHost, windowed: bool) -> bool {
        windowed
    }

    pub(crate) fn windowed_view_state(
        _: &BrowserHost,
        _: &PlatformSurfaceState,
        _: bool,
        _: bool,
    ) -> Option<String> {
        None
    }

    pub(crate) fn windowed_has_native_focus(_: &BrowserHost, _: bool, _: bool) -> Option<bool> {
        None
    }

    pub(crate) fn apply_windowed_focus(_: &BrowserHost, _: bool) {}

    pub(crate) fn attach_media_overlay(_: &BrowserHost, _: &PlatformSurfaceState, _: &str) {}

    pub(crate) fn set_media_overlay(
        _: &BrowserHost,
        _: &PlatformSurfaceState,
        _: &str,
        _: (f32, f32, f32, f32),
    ) {
    }

    pub(crate) fn detach_media_overlay(_: &PlatformSurfaceState) {}

    pub(crate) fn set_agent_badge(
        _: &BrowserHost,
        _: &PlatformSurfaceState,
        _: f32,
        _: Option<(&[u8], u32, u32, [f32; 3], u8)>,
    ) {
    }

    pub(crate) fn set_windowed_corner_cover(
        _: &BrowserHost,
        _: &PlatformSurfaceState,
        _: f32,
        _: f32,
        _: bool,
        _: [f32; 3],
    ) {
    }

    pub(crate) fn set_windowed_frame(
        _: &BrowserHost,
        _: &PlatformSurfaceState,
        _: f32,
        _: f32,
        _: f32,
        _: f32,
        _: f32,
    ) {
    }

    pub(crate) fn set_windowed_corner_radius(
        _: &BrowserHost,
        _: &PlatformSurfaceState,
        _: f32,
        _: f32,
        _: bool,
    ) {
    }

    pub(crate) fn set_windowed_focus_ring(
        _: &BrowserHost,
        _: &PlatformSurfaceState,
        _: f32,
        _: f32,
        _: [f32; 3],
    ) {
    }

    pub(crate) fn set_windowed_hidden(
        _: &BrowserHost,
        _: &PlatformSurfaceState,
        _: &Cell<bool>,
        _: bool,
    ) {
    }

    pub(crate) fn set_windowed_interactive(_: &BrowserHost, _: &PlatformSurfaceState, _: bool) {}

    pub(crate) fn host_in_child_window(
        _: &BrowserHost,
        _: &PlatformSurfaceState,
        _: f64,
        _: f64,
        _: f64,
        _: f64,
    ) -> bool {
        false
    }

    pub(crate) fn ensure_child_window_key(_: &PlatformSurfaceState) -> bool {
        false
    }

    pub(crate) fn hide_child_window(_: &PlatformSurfaceState) -> bool {
        false
    }

    pub(crate) fn raise_windowed_to_front(_: &BrowserHost, _: &PlatformSurfaceState) {}

    pub(crate) fn set_windowed_z_position(_: &BrowserHost, _: &PlatformSurfaceState, _: f64) {}

    pub(crate) fn lower_windowed_to_back(_: &BrowserHost, _: &PlatformSurfaceState) {}

    pub(crate) fn nudge_windowed_repaint(_: &BrowserHost, _: &PlatformSurfaceState) -> bool {
        false
    }

    pub(crate) fn windowed_view_matches_window(_: &BrowserHost, _: isize) -> bool {
        false
    }

    pub(crate) fn try_raise_windowed_to_front(_: &BrowserHost, _: &PlatformSurfaceState) -> bool {
        false
    }

    pub(crate) fn cleanup_surface(_: &BrowserHost, _: &PlatformSurfaceState, _: bool) {}
}
