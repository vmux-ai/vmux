#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::fs;
#[cfg(all(host, feature = "app"))]
use std::fs::File;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::fs::OpenOptions;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::io;
#[cfg(all(host, feature = "app"))]
use std::os::windows::fs::FileExt;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::path::Path;

#[cfg(all(host, feature = "app"))]
use super::FileReadAtBytes;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use super::RegularReadPrepared;

#[cfg(all(host, feature = "app"))]
pub(crate) const SUPPORTS_LOCAL_HOST: bool = true;

#[cfg(all(ui, feature = "ui"))]
pub(crate) const ONBOARDING_SETUP_URL: Option<&'static str> = Some("vmux://start/onboarding/agent");

#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
impl TryFrom<(&Path, &mut OpenOptions)> for RegularReadPrepared {
    type Error = io::Error;

    fn try_from((path, _options): (&Path, &mut OpenOptions)) -> io::Result<Self> {
        let pre_meta = fs::symlink_metadata(path)?;
        if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
            return Err(io::Error::other("source is not a regular file"));
        }
        Ok(Self(()))
    }
}

#[cfg(all(host, feature = "app"))]
impl TryFrom<(&File, &mut [u8], u64)> for FileReadAtBytes {
    type Error = io::Error;

    fn try_from((file, buf, offset): (&File, &mut [u8], u64)) -> io::Result<Self> {
        file.seek_read(buf, offset).map(Self)
    }
}
