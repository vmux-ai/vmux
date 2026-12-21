#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::fs::File;
#[cfg(all(host, any(feature = "app", feature = "thumbnail"), not(unix)))]
use std::fs::OpenOptions;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::io;
#[cfg(all(host, feature = "app", not(unix)))]
use std::io::{Read, Seek, SeekFrom};
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::path::Path;

use super::SessionPlatform;
#[cfg(all(unix, host, any(feature = "app", feature = "thumbnail")))]
use super::unix;

pub(crate) struct Host;

impl SessionPlatform for Host {
    #[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
    fn open_regular_file(path: &Path) -> io::Result<File> {
        #[cfg(unix)]
        {
            unix::open_regular_file(path)
        }
        #[cfg(not(unix))]
        {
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
    }

    #[cfg(all(host, feature = "app"))]
    fn restrict_directory(path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            unix::restrict_directory(path)
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Ok(())
        }
    }

    #[cfg(all(host, feature = "app"))]
    fn read_file_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        #[cfg(unix)]
        {
            unix::read_file_at(file, buf, offset)
        }
        #[cfg(not(unix))]
        {
            let mut file = file.try_clone()?;
            file.seek(SeekFrom::Start(offset))?;
            file.read(buf)
        }
    }

    #[cfg(all(host, feature = "app"))]
    fn supports_local_host() -> bool {
        !cfg!(target_os = "android")
    }

    #[cfg(all(ui, feature = "app"))]
    fn onboarding_setup_url() -> Option<&'static str> {
        (!cfg!(target_os = "ios")).then_some("vmux://start/onboarding/agent")
    }
}
