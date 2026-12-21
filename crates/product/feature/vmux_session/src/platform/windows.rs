#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::fs::{File, OpenOptions};
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::io;
#[cfg(all(host, feature = "app"))]
use std::os::windows::fs::FileExt;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::path::Path;

use super::SessionPlatform;

pub(crate) struct Host;

impl SessionPlatform for Host {
    #[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
    fn open_regular_file(path: &Path) -> io::Result<File> {
        let pre_meta = std::fs::symlink_metadata(path)?;
        if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
            return Err(io::Error::other("source is not a regular file"));
        }
        let file = OpenOptions::new().read(true).open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::other("source is not a regular file"));
        }
        Ok(file)
    }

    #[cfg(all(host, feature = "app"))]
    fn restrict_directory(_path: &Path) -> io::Result<()> {
        Ok(())
    }

    #[cfg(all(host, feature = "app"))]
    fn read_file_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        file.seek_read(buf, offset)
    }

    #[cfg(all(host, feature = "app"))]
    fn supports_local_host() -> bool {
        true
    }

    #[cfg(all(ui, feature = "app"))]
    fn onboarding_setup_url() -> Option<&'static str> {
        Some("vmux://start/onboarding/agent")
    }
}
