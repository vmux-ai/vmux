use std::fmt;

use super::McpOauthCredentials;
use crate::platform::{
    McpAccountLoaded, McpAccountRemoved, McpAccountStored, McpBackendHandle, McpCredentialBackend,
};
#[cfg(all(
    any(target_os = "macos", target_os = "linux", target_os = "windows"),
    test
))]
use crate::safe_storage::SafeStorageContext;
use crate::safe_storage::SafeStorageError;
use crate::{Profile, ProfilePaths};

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

impl std::error::Error for McpCredentialStorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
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

impl From<std::io::Error> for McpCredentialStorageError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

#[derive(Clone)]
pub struct McpCredentialStorage {
    profile: Profile,
    paths: ProfilePaths,
    backend: McpCredentialBackend,
}

impl McpCredentialStorage {
    pub fn at(profile: Profile, paths: ProfilePaths) -> Self {
        Self {
            backend: McpBackendHandle::from(&paths).0,
            profile,
            paths,
        }
    }

    #[cfg(all(
        any(target_os = "macos", target_os = "linux", target_os = "windows"),
        test
    ))]
    pub(crate) fn with_context(
        profile: Profile,
        paths: ProfilePaths,
        context: SafeStorageContext,
    ) -> Self {
        Self {
            profile,
            paths,
            backend: context,
        }
    }

    pub fn load(
        &self,
        server: &str,
    ) -> Result<Option<McpOauthCredentials>, McpCredentialStorageError> {
        McpAccountLoaded::try_from((&self.backend, &self.paths, self.account(server).as_str()))
            .map(|loaded| loaded.0)
    }

    pub fn store(
        &self,
        server: &str,
        credentials: &McpOauthCredentials,
    ) -> Result<(), McpCredentialStorageError> {
        let bytes = serde_json::to_vec(credentials)
            .map_err(|error| McpCredentialStorageError::Encoding(error.to_string()))?;
        McpAccountStored::try_from((
            &self.backend,
            &self.paths,
            self.account(server).as_str(),
            bytes.as_slice(),
        ))
        .map(|_| ())
    }

    pub fn remove(&self, server: &str) -> Result<(), McpCredentialStorageError> {
        McpAccountRemoved::try_from((&self.backend, &self.paths, self.account(server).as_str()))
            .map(|_| ())
    }

    fn account(&self, server: &str) -> String {
        format!("{}:{server}", self.profile)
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
    #[test]
    fn credential_file_names_preserve_distinct_accounts() {
        assert_ne!(
            crate::safe_storage::SafeStorageName::of("work.dev"),
            crate::safe_storage::SafeStorageName::of("work-dev")
        );
        assert_ne!(
            crate::safe_storage::SafeStorageName::of("linear"),
            crate::safe_storage::SafeStorageName::of("linear.")
        );
    }
}
