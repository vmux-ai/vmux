use std::path::Path;

#[cfg(target_os = "linux")]
pub(crate) use linux::Platform;
#[cfg(target_os = "macos")]
pub(crate) use macos::Platform;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) use other::Platform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod other;

pub(crate) trait McpPlatform {
    fn open_external_url(url: &str) -> Result<(), String>;

    fn clear_fallback_oauth_credentials(path: &Path);
}
