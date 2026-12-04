#[cfg(feature = "tray")]
use std::path::Path;

#[cfg(target_os = "macos")]
pub(crate) mod macos_input;
#[cfg(target_os = "macos")]
pub(crate) mod window_input;

#[cfg(feature = "tray")]
pub(crate) struct DesktopFsIo;

#[cfg(feature = "tray")]
impl DesktopFsIo {
    pub(crate) fn read_to_string(path: &Path) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }
}
