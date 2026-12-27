#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use std::time::Duration;

#[cfg(not(target_os = "windows"))]
use bevy_app::prelude::*;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use bevy_ecs::prelude::*;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use bevy_winit::WINIT_WINDOWS;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use vmux_cef::prelude::early_exit_if_subprocess;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use vmux_window::dialog::{DialogButtons, DialogLevel, MessageDialogOutcome, MessageDialogSpec};

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use crate::platform::{DesktopEntry, DesktopEnvConfig, DesktopPlatform, ProcessDesktopEnv};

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

    fn read_env_config() -> DesktopEnvConfig {
        DesktopEnvConfig::from(ProcessDesktopEnv(std::env::vars().collect()))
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
        let request = MessageDialogSpec::new(title, description)
            .level(DialogLevel::Info)
            .buttons(DialogButtons::YesNo);
        Some(MessageDialogOutcome::from(request).0)
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) struct FallbackRuntimePlugin;

#[cfg(not(target_os = "windows"))]
impl Plugin for FallbackRuntimePlugin {
    fn build(&self, _app: &mut App) {}
}
