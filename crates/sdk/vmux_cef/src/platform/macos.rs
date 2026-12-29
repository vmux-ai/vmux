use std::env;
use std::path::PathBuf;

#[cfg(not(feature = "debug"))]
use cef::library_loader::LibraryLoader;

#[cfg(feature = "browser-process")]
pub(crate) use init::{
    configure_child_process_command_line, configure_os_crypt, initialize_cef_platform,
    load_cef_browser_library,
};
#[cfg(feature = "browser-process")]
pub(crate) use message_loop::{
    MessageLoopPumpController, early_exit_if_subprocess, finalize_cef_shutdown,
    install_message_loop_pump, pump_shutdown_iteration, should_use_bevy_tick_pump,
    stop_message_loop_pump,
};
#[cfg(feature = "browser-process")]
pub(crate) use surface::PlatformSurfaceState;

#[cfg(feature = "browser-process")]
pub(crate) mod appearance;
#[cfg(feature = "browser-process")]
pub(crate) mod child_window;
#[cfg(feature = "browser-process")]
pub(crate) mod init;
#[cfg(feature = "browser-process")]
pub(crate) mod media_overlay;
pub(crate) mod message_loop;
#[cfg(feature = "browser-process")]
pub(crate) mod surface;
#[cfg(feature = "browser-process")]
pub(crate) mod window_ops;

pub type PlatformCursorHandle = *mut u8;

pub fn debug_chromium_embedded_framework_dir_path() -> PathBuf {
    env::home_dir()
        .unwrap_or_default()
        .join(".local")
        .join("share")
        .join("Chromium Embedded Framework.framework")
}

pub fn debug_chromium_libraries_path() -> PathBuf {
    debug_chromium_embedded_framework_dir_path().join("Libraries")
}

pub fn debug_render_process_path() -> PathBuf {
    debug_chromium_libraries_path().join("bevy_cef_debug_render_process")
}

pub fn render_process_path() -> Option<PathBuf> {
    let exe_dir = env::current_exe().ok()?.parent()?.to_path_buf();
    let path = exe_dir.join("bevy_cef_render_process");
    path.exists().then_some(path)
}

pub enum RenderLibraryGuard {
    #[cfg(feature = "debug")]
    Debug(message_loop::DebugLibraryLoader),
    #[cfg(not(feature = "debug"))]
    Bundled(LibraryLoader),
}

pub fn load_cef_render_library() -> RenderLibraryGuard {
    #[cfg(feature = "debug")]
    {
        let loader = message_loop::DebugLibraryLoader::default();
        assert!(message_loop::load_debug_library(&loader));
        RenderLibraryGuard::Debug(loader)
    }
    #[cfg(not(feature = "debug"))]
    {
        let exe = env::current_exe().expect("current_exe for CEF render library");
        let loader = LibraryLoader::new(&exe, true);
        assert!(loader.load());
        RenderLibraryGuard::Bundled(loader)
    }
}
