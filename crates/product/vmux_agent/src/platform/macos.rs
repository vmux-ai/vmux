use std::path::Path;
use std::str;

use vmux_profile::{CredentialStore, CredentialValue, CredentialWritten, Profile};

use super::{CredentialPresence, CredentialRead, CredentialStorageSupport, CredentialWrite};

impl From<()> for CredentialStorageSupport {
    fn from((): ()) -> Self {
        Self(true)
    }
}

impl From<&str> for CredentialPresence {
    fn from(variable: &str) -> Self {
        let store = CredentialStore::from("acp");
        Self(matches!(
            CredentialValue::try_from((&store, variable)),
            Ok(CredentialValue(Some(key))) if !key.is_empty()
        ))
    }
}

impl TryFrom<(&Path, &str)> for CredentialRead {
    type Error = String;

    fn try_from((application_data, variable): (&Path, &str)) -> Result<Self, String> {
        let store =
            CredentialStore::from((Profile::current(), application_data.to_path_buf(), "acp"));
        match CredentialValue::try_from((&store, variable))
            .map_err(|error| error.to_string())?
            .0
        {
            Some(value) => Ok(Self(str::from_utf8(&value).ok().map(str::to_owned))),
            None => Ok(Self(None)),
        }
    }
}

impl TryFrom<(&str, &[u8])> for CredentialWrite {
    type Error = String;

    fn try_from((variable, value): (&str, &[u8])) -> Result<Self, String> {
        let store = CredentialStore::from("acp");
        CredentialWritten::try_from((&store, variable, value))
            .map(|_| Self(()))
            .map_err(|error| error.to_string())
    }
}
