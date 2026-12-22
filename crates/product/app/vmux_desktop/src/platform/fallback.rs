#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use std::time::Duration;

#[cfg(not(target_os = "windows"))]
use bevy::prelude::*;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use bevy::winit::WINIT_WINDOWS;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use bevy_cef::prelude::early_exit_if_subprocess;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use vmux_window::dialog::{
    DialogButtons, DialogLevel, MessageDialogRequest, show_blocking_message,
};

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use crate::platform::{DesktopEntry, DesktopPlatform};
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use crate::window::DesktopWindow;

pub(crate) use deep_link::FallbackDeepLinkPlugin;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub use desktop::DesktopPlatformPlugin;
#[cfg(not(target_os = "windows"))]
pub(crate) use menu::FallbackMenuPlugin;
pub(crate) use surface::FallbackSurfacePlugin;

mod deep_link;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod desktop;
#[cfg(not(target_os = "windows"))]
mod menu;
mod surface;

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub struct Host;

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
impl DesktopEntry for Host {
    fn before_panic_hook() {}

    fn after_panic_hook() {
        early_exit_if_subprocess();
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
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

#[cfg(not(target_os = "windows"))]
pub(crate) struct FallbackRuntimePlugin;

#[cfg(not(target_os = "windows"))]
impl Plugin for FallbackRuntimePlugin {
    fn build(&self, _app: &mut App) {}
}
