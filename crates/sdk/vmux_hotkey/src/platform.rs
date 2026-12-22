#[cfg(target_os = "macos")]
pub(crate) use macos::{NativeHotkeyHandle, PRIMARY_MODIFIER_IS_SUPER};
#[cfg(not(target_os = "macos"))]
pub(crate) use other::{NativeHotkeyHandle, PRIMARY_MODIFIER_IS_SUPER};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod other;
