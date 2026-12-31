use std::error::Error;
use std::{fmt, io};

use super::McpOauthCredentials;
use crate::platform::{
    McpAccountLoadRequest, McpAccountRemoved, McpAccountStored, McpBackendHandle,
    McpCredentialBackend,
};
#[cfg(all(
    any(target_os = "macos", target_os = "linux", target_os = "windows"),
    test
))]
use crate::safe_storage::SafeStorageContext;
use crate::safe_storage::SafeStorageError;
use crate::{Paths, Profile};

#[derive(Debug)]
pub enum McpCredentialStorageError {
    Encoding(String),
    SafeStorage(SafeStorageError),
    MissingParentPath,
    Io(String),
}

impl fmt::Display for McpCredentialStorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Encoding(detail) | Self::Io(detail) => formatter.write_str(detail),
            Self::SafeStorage(error) => error.fmt(formatter),
            Self::MissingParentPath => formatter.write_str("MCP credential path has no parent"),
        }
    }
}

impl Error for McpCredentialStorageError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::SafeStorage(error) => Some(error),
            _ => None,
        }
    }
}

impl From<SafeStorageError> for McpCredentialStorageError {
    fn from(error: SafeStorageError) -> Self {
        Self::SafeStorage(error)
    }
}

impl From<io::Error> for McpCredentialStorageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

#[derive(Clone)]
pub struct McpCredentialStorage {
    profile: Profile,
    paths: Paths,
    backend: McpCredentialBackend,
}

impl From<(Profile, Paths)> for McpCredentialStorage {
    fn from((profile, paths): (Profile, Paths)) -> Self {
        Self {
            backend: McpBackendHandle::from(&paths).0,
            profile,
            paths,
        }
    }
}

#[cfg(all(
    any(target_os = "macos", target_os = "linux", target_os = "windows"),
    test
))]
impl From<(Profile, Paths, SafeStorageContext)> for McpCredentialStorage {
    fn from((profile, paths, backend): (Profile, Paths, SafeStorageContext)) -> Self {
        Self {
            profile,
            paths,
            backend,
        }
    }
}

pub struct McpCredentialsLoaded(pub Option<McpOauthCredentials>);

impl TryFrom<(&McpCredentialStorage, &str)> for McpCredentialsLoaded {
    type Error = McpCredentialStorageError;

    fn try_from((storage, server): (&McpCredentialStorage, &str)) -> Result<Self, Self::Error> {
        let account = format!("{}:{server}", storage.profile);
        Option::<McpOauthCredentials>::try_from(McpAccountLoadRequest(
            &storage.backend,
            &storage.paths,
            account.as_str(),
        ))
        .map(Self)
    }
}

pub struct McpCredentialsStored;

impl TryFrom<(&McpCredentialStorage, &str, &McpOauthCredentials)> for McpCredentialsStored {
    type Error = McpCredentialStorageError;

    fn try_from(
        (storage, server, credentials): (&McpCredentialStorage, &str, &McpOauthCredentials),
    ) -> Result<Self, Self::Error> {
        let account = format!("{}:{server}", storage.profile);
        let bytes = serde_json::to_vec(credentials)
            .map_err(|error| McpCredentialStorageError::Encoding(error.to_string()))?;
        McpAccountStored::try_from((
            &storage.backend,
            &storage.paths,
            account.as_str(),
            bytes.as_slice(),
        ))
        .map(|_| Self)
    }
}

pub struct McpCredentialsRemoved;

impl TryFrom<(&McpCredentialStorage, &str)> for McpCredentialsRemoved {
    type Error = McpCredentialStorageError;

    fn try_from((storage, server): (&McpCredentialStorage, &str)) -> Result<Self, Self::Error> {
        let account = format!("{}:{server}", storage.profile);
        McpAccountRemoved::try_from((&storage.backend, &storage.paths, account.as_str()))
            .map(|_| Self)
    }
}

impl TryFrom<&[u8]> for McpOauthCredentials {
    type Error = McpCredentialStorageError;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        serde_json::from_slice(bytes)
            .map_err(|error| McpCredentialStorageError::Encoding(error.to_string()))
    }
}

impl fmt::Debug for McpCredentialStorage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpCredentialStorage")
            .field("profile", &self.profile)
            .field("paths", &self.paths)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use crate::safe_storage::SafeStorageName;

    #[test]
    fn credential_file_names_preserve_distinct_accounts() {
        assert_ne!(
            SafeStorageName::from("work.dev").0,
            SafeStorageName::from("work-dev").0
        );
        assert_ne!(
            SafeStorageName::from("linear").0,
            SafeStorageName::from("linear.").0
        );
    }
}
