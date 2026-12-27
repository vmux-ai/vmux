#[cfg(target_os = "linux")]
pub(crate) use linux::PlatformAutostartPlugin;
#[cfg(target_os = "macos")]
pub(crate) use macos::PlatformAutostartPlugin;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use other::PlatformAutostartPlugin;
#[cfg(target_os = "windows")]
pub(crate) use windows::PlatformAutostartPlugin;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod other;
#[cfg(target_os = "windows")]
mod windows;
