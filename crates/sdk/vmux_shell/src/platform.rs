use std::path::Path;

use crate::ShellError;

#[cfg(target_os = "linux")]
pub(crate) use linux::Platform as Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Platform as Host;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use other::Platform as Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Platform as Host;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod other;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) trait ShellPlatform {
    fn open_external(url: &str) -> Result<(), ShellError>;

    fn reveal_path(path: &Path) -> Result<(), ShellError>;

    fn trash_path(path: &Path) -> Result<(), ShellError>;
}
