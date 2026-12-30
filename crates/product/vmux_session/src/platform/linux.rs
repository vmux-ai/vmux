#[cfg(all(host, feature = "app"))]
use std::fs::File;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::fs::OpenOptions;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::io;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use std::path::Path;

#[cfg(all(host, feature = "app"))]
use super::FileReadAtBytes;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use super::RegularReadPrepared;
#[cfg(all(host, feature = "app"))]
use super::unix::UnixReadAt;
#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
use super::unix::UnixRegularReadFlags;

#[cfg(all(host, feature = "app"))]
pub(crate) const SUPPORTS_LOCAL_HOST: bool = true;

#[cfg(all(ui, feature = "ui"))]
pub(crate) const ONBOARDING_SETUP_URL: Option<&'static str> = Some("vmux://start/onboarding/agent");

#[cfg(all(host, any(feature = "app", feature = "thumbnail")))]
impl TryFrom<(&Path, &mut OpenOptions)> for RegularReadPrepared {
    type Error = io::Error;

    fn try_from((_path, options): (&Path, &mut OpenOptions)) -> io::Result<Self> {
        let _ = UnixRegularReadFlags::from(options);
        Ok(Self(()))
    }
}

#[cfg(all(host, feature = "app"))]
impl TryFrom<(&File, &mut [u8], u64)> for FileReadAtBytes {
    type Error = io::Error;

    fn try_from((file, buf, offset): (&File, &mut [u8], u64)) -> io::Result<Self> {
        UnixReadAt::try_from((file, buf, offset)).map(|bytes| Self(bytes.0))
    }
}
