#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::fs::{File, OpenOptions};
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::io;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::path::Path;

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub(crate) use fallback::Host;
#[cfg(target_os = "linux")]
pub(crate) use linux::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(windows)]
pub(crate) use windows::Host;

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, host, any(feature = "app", feature = "thumbnail")))]
mod unix;
#[cfg(windows)]
mod windows;

pub(crate) trait SessionPlatform {
    #[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
    fn prepare_regular_read(path: &Path, options: &mut OpenOptions) -> io::Result<()>;

    #[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
    fn open_regular_read(path: &Path) -> io::Result<(File, u64)> {
        let mut options = OpenOptions::new();
        options.read(true);
        Self::prepare_regular_read(path, &mut options)?;
        let file = options.open(path)?;
        let metadata = file.metadata()?;
        if !metadata.file_type().is_file() {
            return Err(io::Error::other("source is not a regular file"));
        }
        Ok((file, metadata.len()))
    }

    #[cfg(all(host, feature = "app"))]
    fn restrict_directory(path: &Path) -> io::Result<()>;

    #[cfg(all(host, feature = "app"))]
    fn read_file_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize>;

    #[cfg(all(host, feature = "app"))]
    fn supports_local_host() -> bool;

    #[cfg(all(ui, feature = "ui"))]
    fn onboarding_setup_url() -> Option<&'static str>;
}
