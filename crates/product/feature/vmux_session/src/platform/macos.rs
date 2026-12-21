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
use super::unix::UnixHost;

pub(crate) struct Host;

impl SessionPlatform for Host {
    #[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
    fn prepare_regular_read(path: &Path, options: &mut OpenOptions) -> io::Result<()> {
        UnixHost::prepare_regular_read(path, options)
    }

    #[cfg(all(host, feature = "app"))]
    fn restrict_directory(path: &Path) -> io::Result<()> {
        UnixHost::restrict_directory(path)
    }

    #[cfg(all(host, feature = "app"))]
    fn read_file_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        UnixHost::read_file_at(file, buf, offset)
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
