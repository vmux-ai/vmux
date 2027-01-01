use std::fs::{Metadata, OpenOptions};
use std::path::Path;
use std::time::UNIX_EPOCH;

use super::{
    CredentialPresence, CredentialRead, CredentialStorageSupport, CredentialWrite, FileIdentity,
    PathSeparator, RegularReadonlyFlags,
};

impl From<()> for PathSeparator {
    fn from((): ()) -> Self {
        Self(';')
    }
}

impl From<&mut OpenOptions> for RegularReadonlyFlags {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

impl TryFrom<(&Path, &Metadata)> for FileIdentity {
    type Error = String;

    fn try_from((path, metadata): (&Path, &Metadata)) -> Result<Self, String> {
        let created = metadata
            .created()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|time| time.as_nanos())
            .ok_or("native file creation identity is unavailable")?;
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        Ok(Self(format!("file:{}:{created}", path.display())))
    }
}

impl From<()> for CredentialStorageSupport {
    fn from((): ()) -> Self {
        Self(false)
    }
}

impl From<&str> for CredentialPresence {
    fn from(_variable: &str) -> Self {
        Self(false)
    }
}

impl TryFrom<(&Path, &str)> for CredentialRead {
    type Error = String;

    fn try_from((_application_data, _variable): (&Path, &str)) -> Result<Self, String> {
        Ok(Self(None))
    }
}

impl TryFrom<(&str, &[u8])> for CredentialWrite {
    type Error = String;

    fn try_from((_variable, _value): (&str, &[u8])) -> Result<Self, String> {
        Err("credential storage is not supported on this platform".into())
    }
}
