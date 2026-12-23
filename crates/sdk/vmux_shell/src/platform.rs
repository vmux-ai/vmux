#[cfg(target_os = "linux")]
pub(crate) use linux::LinuxShellPlatformPlugin as ShellPlatformPlugin;
#[cfg(target_os = "macos")]
pub(crate) use macos::MacOsShellPlatformPlugin as ShellPlatformPlugin;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use other::FallbackShellPlatformPlugin as ShellPlatformPlugin;
#[cfg(target_os = "windows")]
pub(crate) use windows::WindowsShellPlatformPlugin as ShellPlatformPlugin;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod other;
#[cfg(target_os = "windows")]
mod windows;
