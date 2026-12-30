#[cfg(all(host, not(unix), any(feature = "app", feature = "thumbnail")))]
use std::fs;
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

#[cfg(all(host, feature = "app"))]
use super::FileReadAtBytes;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use super::RegularReadPrepared;
#[cfg(all(unix, host, feature = "app"))]
use super::unix::UnixReadAt;
#[cfg(all(unix, host, any(feature = "app", feature = "thumbnail")))]
use super::unix::UnixRegularReadFlags;

#[cfg(all(host, feature = "app"))]
pub(crate) const SUPPORTS_LOCAL_HOST: bool = !cfg!(target_os = "android");

#[cfg(all(ui, feature = "ui"))]
pub(crate) const ONBOARDING_SETUP_URL: Option<&'static str> = if cfg!(target_os = "ios") {
    None
} else {
    Some("vmux://start/onboarding/agent")
};

#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
impl TryFrom<(&Path, &mut OpenOptions)> for RegularReadPrepared {
    type Error = io::Error;

    fn try_from((path, options): (&Path, &mut OpenOptions)) -> io::Result<Self> {
        #[cfg(unix)]
        {
            let _ = path;
            let _ = UnixRegularReadFlags::from(options);
            Ok(Self(()))
        }
        #[cfg(not(unix))]
        {
            let _ = options;
            let pre_meta = fs::symlink_metadata(path)?;
            if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
                return Err(io::Error::other("source is not a regular file"));
            }
            Ok(Self(()))
        }
    }
}

#[cfg(all(host, feature = "app"))]
impl TryFrom<(&File, &mut [u8], u64)> for FileReadAtBytes {
    type Error = io::Error;

    fn try_from((file, buf, offset): (&File, &mut [u8], u64)) -> io::Result<Self> {
        #[cfg(unix)]
        {
            UnixReadAt::try_from((file, buf, offset)).map(|bytes| Self(bytes.0))
        }
        #[cfg(not(unix))]
        {
            let mut file = file.try_clone()?;
            file.seek(SeekFrom::Start(offset))?;
            file.read(buf).map(Self)
        }
    }
}
