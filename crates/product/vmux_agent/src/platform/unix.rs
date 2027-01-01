use std::fs::{Metadata, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::UNIX_EPOCH;

#[cfg(not(target_os = "macos"))]
use super::{CredentialPresence, CredentialRead, CredentialStorageSupport, CredentialWrite};
use super::{FileIdentity, PathSeparator, RegularReadonlyFlags};

impl From<()> for PathSeparator {
    fn from((): ()) -> Self {
        Self(':')
    }
}

impl From<&mut OpenOptions> for RegularReadonlyFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

impl TryFrom<(&Path, &Metadata)> for FileIdentity {
    type Error = String;

    fn try_from((path, metadata): (&Path, &Metadata)) -> Result<Self, String> {
        let _ = path;
        let created = metadata
            .created()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|time| time.as_nanos());
        Ok(Self(format!(
            "unix:{}:{}:{created:?}",
            metadata.dev(),
            metadata.ino()
        )))
    }
}

#[cfg(not(target_os = "macos"))]
impl From<()> for CredentialStorageSupport {
    fn from((): ()) -> Self {
        Self(false)
    }
}

#[cfg(not(target_os = "macos"))]
impl From<&str> for CredentialPresence {
    fn from(_variable: &str) -> Self {
        Self(false)
    }
}

#[cfg(not(target_os = "macos"))]
impl TryFrom<(&Path, &str)> for CredentialRead {
    type Error = String;

    fn try_from((_application_data, _variable): (&Path, &str)) -> Result<Self, String> {
        Ok(Self(None))
    }
}

#[cfg(not(target_os = "macos"))]
impl TryFrom<(&str, &[u8])> for CredentialWrite {
    type Error = String;

    fn try_from((_variable, _value): (&str, &[u8])) -> Result<Self, String> {
        Err("credential storage is not supported on this platform".into())
    }
}
