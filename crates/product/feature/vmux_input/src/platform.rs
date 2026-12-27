use bevy_ecs::prelude::{Entity, Query};
use bevy_window::prelude::Window;
use vmux_api::input::KeyModifiers;

use crate::pointer::PointerState;
pub use codec::{InputDisplayBackend, InputKeyboardLayout};

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::{FallbackKeyboardPlugin as KeyboardPlatformPlugin, Host};
#[cfg(target_os = "linux")]
pub(crate) use linux::{Host, LinuxKeyboardPlugin as KeyboardPlatformPlugin};
#[cfg(target_os = "macos")]
pub(crate) use macos::{Host, MacosKeyboardPlugin as KeyboardPlatformPlugin};
#[cfg(target_os = "windows")]
pub(crate) use windows::{Host, WindowsKeyboardPlugin as KeyboardPlatformPlugin};

mod codec;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) trait InputPlatform {
    fn current_modifiers() -> KeyModifiers;

    fn keyboard_layout() -> InputKeyboardLayout;

    fn double_click_interval_ms() -> u32;

    fn primary_modifier_is_super() -> bool;

    fn native_windows(windows: &Query<(Entity, &Window, &PointerState)>) -> Vec<(Entity, isize)> {
        let _ = windows;
        Vec::new()
    }
}
