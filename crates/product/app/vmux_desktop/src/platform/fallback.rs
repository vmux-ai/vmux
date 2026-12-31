#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use std::env;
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
use crate::platform::{
    AfterPanicHook, BeforePanicHook, DesktopEnvConfig, MediaPermissionPromptOutcome,
    MediaPermissionPromptRequest, ProcessDesktopEnv, WindowAppId, WindowFocused,
};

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
pub(crate) const MIN_FOREGROUND_CEF_WAKE_INTERVAL: Duration = Duration::from_nanos(33_333_333);

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(crate) const STARTS_HIDDEN_FOR_NATIVE_GLASS: bool = false;

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
impl From<()> for BeforePanicHook {
    fn from((): ()) -> Self {
        Self
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
impl From<()> for AfterPanicHook {
    fn from((): ()) -> Self {
        early_exit_if_subprocess();
        Self
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
impl From<()> for DesktopEnvConfig {
    fn from((): ()) -> Self {
        Self::from(ProcessDesktopEnv(env::vars().collect()))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
impl From<WindowAppId> for Option<String> {
    fn from(_: WindowAppId) -> Self {
        None
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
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

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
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

#[cfg(not(target_os = "windows"))]
pub(crate) struct FallbackRuntimePlugin;

#[cfg(not(target_os = "windows"))]
impl Plugin for FallbackRuntimePlugin {
    fn build(&self, _app: &mut App) {}
}
