use std::time::Duration;

use bevy::prelude::Entity;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) use fallback::FallbackMenuPlugin as MenuPlatformPlugin;
#[cfg(not(target_os = "macos"))]
pub use fallback::Host;
#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::{
    FallbackDeepLinkPlugin as DeepLinkPlatformPlugin,
    FallbackRuntimePlugin as RuntimePlatformPlugin, FallbackSurfacePlugin as SurfacePlatformPlugin,
};
pub(crate) use fullscreen::WindowFullscreenPlatformPlugin;
#[cfg(target_os = "macos")]
pub use macos::Host;
#[cfg(all(target_os = "macos", test))]
pub(crate) use macos::{EditMenuControl, EditMenuHandles};
#[cfg(target_os = "macos")]
pub(crate) use macos::{
    MacosDeepLinkPlugin as DeepLinkPlatformPlugin, MacosMenuPlugin as MenuPlatformPlugin,
    MacosRuntimePlugin as RuntimePlatformPlugin, MacosSurfacePlugin as SurfacePlatformPlugin,
    WindowInputInbox, WindowInputInboxOps,
};
#[cfg(target_os = "windows")]
pub(crate) use windows::WindowsMenuPlugin as MenuPlatformPlugin;

#[cfg(not(target_os = "macos"))]
mod fallback;
mod fullscreen;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

pub trait DesktopEntry {
    fn before_panic_hook();

    fn after_panic_hook();
}

pub(crate) trait DesktopPlatform {
    const MIN_FOREGROUND_CEF_WAKE_INTERVAL: Duration;
    const STARTS_HIDDEN_FOR_NATIVE_GLASS: bool;

    fn background_enabled() -> bool;

    fn focus_window(window_entity: Entity) -> bool;

    fn prompt_media_permission(
        title: &str,
        description: &str,
        allow_label: &str,
        block_label: &str,
        symbol: &str,
    ) -> Option<bool>;
}
