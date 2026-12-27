#[cfg(target_os = "linux")]
pub(crate) use linux::PlatformDeepLinkPlugin;
#[cfg(target_os = "macos")]
pub(crate) use macos::PlatformDeepLinkPlugin;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use other::PlatformDeepLinkPlugin;
#[cfg(target_os = "windows")]
pub(crate) use windows::PlatformDeepLinkPlugin;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod other;
#[cfg(target_os = "windows")]
mod windows;
