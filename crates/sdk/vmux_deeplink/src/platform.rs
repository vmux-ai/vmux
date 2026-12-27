use crate::model::DeepLinkReceived;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod other;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
pub(crate) type Host = linux::Platform;
#[cfg(target_os = "macos")]
pub(crate) type Host = macos::Platform;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) type Host = other::Platform;
#[cfg(target_os = "windows")]
pub(crate) type Host = windows::Platform;

pub(crate) trait DeepLinkPlatform {
    fn extract_argv(args: &[String]) -> Vec<DeepLinkReceived>;

    fn current_process_argv() -> Vec<DeepLinkReceived>;
}
