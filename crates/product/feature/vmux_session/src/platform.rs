#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::fs::{File, OpenOptions};
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::io;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::path::Path;

#[cfg(all(
    not(any(target_os = "macos", target_os = "linux", windows)),
    ui,
    feature = "ui"
))]
pub(crate) use fallback::ONBOARDING_SETUP_URL;
#[cfg(all(
    not(any(target_os = "macos", target_os = "linux", windows)),
    host,
    feature = "app"
))]
pub(crate) use fallback::SUPPORTS_LOCAL_HOST;
#[cfg(all(target_os = "linux", ui, feature = "ui"))]
pub(crate) use linux::ONBOARDING_SETUP_URL;
#[cfg(all(target_os = "linux", host, feature = "app"))]
pub(crate) use linux::SUPPORTS_LOCAL_HOST;
#[cfg(all(target_os = "macos", ui, feature = "ui"))]
pub(crate) use macos::ONBOARDING_SETUP_URL;
#[cfg(all(target_os = "macos", host, feature = "app"))]
pub(crate) use macos::SUPPORTS_LOCAL_HOST;
#[cfg(all(windows, ui, feature = "ui"))]
pub(crate) use windows::ONBOARDING_SETUP_URL;
#[cfg(all(windows, host, feature = "app"))]
pub(crate) use windows::SUPPORTS_LOCAL_HOST;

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

#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
pub(crate) struct RegularReadPrepared(pub(crate) ());

#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
pub(crate) struct RegularReadFile(pub(crate) (File, u64));

#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
impl TryFrom<&Path> for RegularReadFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = RegularReadPrepared::try_from((path, &mut options))?;
        let file = options.open(path)?;
        let metadata = file.metadata()?;
        if !metadata.file_type().is_file() {
            return Err(io::Error::other("source is not a regular file"));
        }
        Ok(Self((file, metadata.len())))
    }
}

#[cfg(all(host, feature = "app"))]
pub(crate) struct FileReadAtBytes(pub(crate) usize);
