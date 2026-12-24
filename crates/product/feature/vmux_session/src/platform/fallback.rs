#[cfg(all(host, feature = "app"))]
use std::fs::File;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::fs::OpenOptions;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::io;
#[cfg(all(host, feature = "app", not(unix)))]
use std::io::{Read, Seek, SeekFrom};
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::path::Path;

use super::SessionPlatform;
#[cfg(all(unix, host, any(feature = "app", feature = "thumbnail")))]
use super::unix::UnixRegularReadFlags;
#[cfg(all(unix, host, feature = "app"))]
use super::unix::{UnixDirectory, UnixReadAt};

pub(crate) struct Host;

impl SessionPlatform for Host {
    #[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
    fn prepare_regular_read(path: &Path, options: &mut OpenOptions) -> io::Result<()> {
        #[cfg(unix)]
        {
            let _ = path;
            UnixRegularReadFlags::NOFOLLOW_NONBLOCK.apply(options)
        }
        #[cfg(not(unix))]
        {
            let _ = options;
            let pre_meta = std::fs::symlink_metadata(path)?;
            if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
                return Err(io::Error::other("source is not a regular file"));
            }
            Ok(())
        }
    }

    #[cfg(all(host, feature = "app"))]
    fn restrict_directory(path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            UnixDirectory(path).restrict()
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
            UnixReadAt { file, offset }.read(buf)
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

    #[cfg(all(ui, feature = "ui"))]
    fn onboarding_setup_url() -> Option<&'static str> {
        (!cfg!(target_os = "ios")).then_some("vmux://start/onboarding/agent")
    }
}
