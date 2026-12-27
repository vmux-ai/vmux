#[cfg(target_os = "macos")]
pub(crate) use macos::MacosMenuPlatformPlugin as MenuPlatformPlugin;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) use other::OtherMenuPlatformPlugin as MenuPlatformPlugin;
#[cfg(target_os = "windows")]
pub(crate) use windows::WindowsMenuPlatformPlugin as MenuPlatformPlugin;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod other;
#[cfg(target_os = "windows")]
mod windows;
