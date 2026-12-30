use bevy_ecs::prelude::Entity;
#[cfg(not(target_os = "macos"))]
use bevy_ecs::prelude::Query;
#[cfg(not(target_os = "macos"))]
use bevy_window::prelude::Window;

#[cfg(not(target_os = "macos"))]
use crate::pointer::PointerState;
pub use codec::{InputDisplayBackend, InputKeyboardLayout};

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::FallbackKeyboardPlugin as KeyboardPlatformPlugin;
#[cfg(target_os = "linux")]
pub(crate) use linux::LinuxKeyboardPlugin as KeyboardPlatformPlugin;
#[cfg(target_os = "macos")]
pub(crate) use macos::MacosKeyboardPlugin as KeyboardPlatformPlugin;
#[cfg(target_os = "windows")]
pub(crate) use windows::WindowsKeyboardPlugin as KeyboardPlatformPlugin;

mod codec;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) struct NativeWindowHandles(pub(crate) Vec<(Entity, isize)>);

#[cfg(not(target_os = "macos"))]
impl From<&Query<'_, '_, (Entity, &Window, &PointerState)>> for NativeWindowHandles {
    fn from(_windows: &Query<'_, '_, (Entity, &Window, &PointerState)>) -> Self {
        Self(Vec::new())
    }
}
