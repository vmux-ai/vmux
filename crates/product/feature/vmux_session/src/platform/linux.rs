#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::fs::File;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::io;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::path::Path;

use super::SessionPlatform;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use super::unix;

pub(crate) struct Host;

impl SessionPlatform for Host {
    #[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
    fn open_regular_file(path: &Path) -> io::Result<File> {
        unix::open_regular_file(path)
    }

    #[cfg(all(host, feature = "app"))]
    fn restrict_directory(path: &Path) -> io::Result<()> {
        unix::restrict_directory(path)
    }

    #[cfg(all(host, feature = "app"))]
    fn read_file_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        unix::read_file_at(file, buf, offset)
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
