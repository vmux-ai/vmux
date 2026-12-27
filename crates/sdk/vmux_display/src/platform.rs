#[cfg(target_os = "linux")]
pub(crate) use linux::PlatformDisplayPlugin;
#[cfg(target_os = "macos")]
pub(crate) use macos::PlatformDisplayPlugin;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(crate) use other::PlatformDisplayPlugin;
#[cfg(target_os = "windows")]
pub(crate) use windows::PlatformDisplayPlugin;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", test))]
mod linux_codec;
#[cfg(any(target_os = "linux", test))]
mod linux_json;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod other;
#[cfg(any(target_os = "windows", test))]
mod win32_codec;
#[cfg(target_os = "windows")]
mod windows;
