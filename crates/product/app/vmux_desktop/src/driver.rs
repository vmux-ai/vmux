use vmux_path::{AtomicFile, BoundedFile};

#[cfg(target_os = "macos")]
pub(crate) mod macos_input;
#[cfg(target_os = "macos")]
pub(crate) mod macos_url;
#[cfg(target_os = "macos")]
pub(crate) mod macos_window;
#[cfg(target_os = "macos")]
pub(crate) mod window_input;

pub(crate) struct MediaPermissionIo;

impl MediaPermissionIo {
    const MAX_BYTES: u64 = 1024 * 1024;

    pub(crate) fn read(path: &std::path::Path) -> std::io::Result<String> {
        BoundedFile::read_regular_to_string(path, Self::MAX_BYTES)
    }

    pub(crate) fn write(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
        AtomicFile::write(path, bytes)
    }
}
