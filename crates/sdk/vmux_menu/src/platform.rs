#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::FallbackMenuPlatformPlugin as MenuPlatformPlugin;
#[cfg(target_os = "linux")]
pub(crate) use linux::LinuxMenuPlatformPlugin as MenuPlatformPlugin;
#[cfg(target_os = "macos")]
pub(crate) use macos::MacosMenuPlatformPlugin as MenuPlatformPlugin;
#[cfg(target_os = "windows")]
pub(crate) use windows::WindowsMenuPlatformPlugin as MenuPlatformPlugin;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;
