#[cfg(all(host, feature = "app"))]
use std::fs::File;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::fs::OpenOptions;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::io;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::path::Path;

use super::SessionPlatform;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use super::unix::UnixRegularReadFlags;
#[cfg(all(host, feature = "app"))]
use super::unix::{UnixDirectory, UnixReadAt};

pub(crate) struct Host;

impl SessionPlatform for Host {
    #[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
    fn prepare_regular_read(_path: &Path, options: &mut OpenOptions) -> io::Result<()> {
        UnixRegularReadFlags::NOFOLLOW_NONBLOCK.apply(options)
    }

    #[cfg(all(host, feature = "app"))]
    fn restrict_directory(path: &Path) -> io::Result<()> {
        UnixDirectory(path).restrict()
    }

    #[cfg(all(host, feature = "app"))]
    fn read_file_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        UnixReadAt { file, offset }.read(buf)
    }

    #[cfg(all(host, feature = "app"))]
    fn supports_local_host() -> bool {
        true
    }

    #[cfg(all(ui, feature = "ui"))]
    fn onboarding_setup_url() -> Option<&'static str> {
        Some("vmux://start/onboarding/agent")
    }
}
