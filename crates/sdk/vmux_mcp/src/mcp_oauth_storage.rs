use std::io::{self, ErrorKind};
use std::path::PathBuf;

use vmux_path::{AtomicPublication, BoundedRegular, SecurePath};
use vmux_profile::mcp_credentials::{
    McpCredentialStorage, McpCredentialStorageError, McpCredentialsLoaded, McpCredentialsRemoved,
    McpCredentialsStored, McpOauthCredentials,
};
use vmux_profile::safe_storage::{SafeStorageError, SafeStorageName};
use vmux_profile::{Paths, Profile, StateDirectory};
use vmux_tool::io::MAX_CONFIG_READ_BYTES;

use crate::platform::ClearedFallbackOauthCredentials;
use crate::storage::RemovedFile;

pub(crate) struct McpOauthStorage {
    profile: Profile,
    paths: Paths,
    storage: McpCredentialStorage,
}

impl From<(Profile, Paths)> for McpOauthStorage {
    fn from((profile, paths): (Profile, Paths)) -> Self {
        let storage = McpCredentialStorage::from((profile.clone(), paths.clone()));
        Self {
            profile,
            paths,
            storage,
        }
    }
}

pub(crate) struct LoadedOauthCredentials(pub(crate) Option<McpOauthCredentials>);

impl TryFrom<(&McpOauthStorage, &str)> for LoadedOauthCredentials {
    type Error = String;

    fn try_from((storage, server_id): (&McpOauthStorage, &str)) -> Result<Self, Self::Error> {
        let fallback_path = || {
            let account = format!("{}:{server_id}", storage.profile);
            PathBuf::from(StateDirectory(&storage.paths))
                .join("mcp-credentials")
                .join(format!(
                    "{}.json",
                    SafeStorageName::from(account.as_str()).0
                ))
        };
        let read_fallback = || match Vec::<u8>::try_from(BoundedRegular(
            (fallback_path()).as_ref(),
            MAX_CONFIG_READ_BYTES,
        )) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(|value| Self(Some(value)))
                .map_err(|err| err.to_string()),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Self(None)),
            Err(err) => Err(err.to_string()),
        };
        match McpCredentialsLoaded::try_from((&storage.storage, server_id)) {
            Ok(McpCredentialsLoaded(Some(value))) => Ok(Self(Some(value))),
            Ok(McpCredentialsLoaded(None)) => read_fallback(),
            Err(McpCredentialStorageError::SafeStorage(
                SafeStorageError::DesktopProcessRequired,
            )) => read_fallback(),
            Err(error) => Err(error.to_string()),
        }
    }
}

pub(crate) struct OauthStorageOutcome;

impl TryFrom<(&McpOauthStorage, &str, &McpOauthCredentials)> for OauthStorageOutcome {
    type Error = String;

    fn try_from(
        (storage, server_id, credentials): (&McpOauthStorage, &str, &McpOauthCredentials),
    ) -> Result<Self, Self::Error> {
        let account = format!("{}:{server_id}", storage.profile);
        let fallback = PathBuf::from(StateDirectory(&storage.paths))
            .join("mcp-credentials")
            .join(format!(
                "{}.json",
                SafeStorageName::from(account.as_str()).0
            ));
        match McpCredentialsStored::try_from((&storage.storage, server_id, credentials)) {
            Ok(_) => {
                let _ = ClearedFallbackOauthCredentials::from(fallback.as_path());
                Ok(Self)
            }
            Err(McpCredentialStorageError::SafeStorage(
                SafeStorageError::DesktopProcessRequired,
            )) => {
                let bytes = serde_json::to_vec(credentials).map_err(|err| err.to_string())?;
                fallback
                    .parent()
                    .ok_or_else(|| io::Error::other("MCP credential path has no parent"))
                    .and_then(|_| {
                        AtomicPublication::from((
                            fallback.as_ref(),
                            bytes.as_ref(),
                            SecurePath::PRIVATE_FILE_MODE,
                        ))
                        .result
                    })
                    .map_err(|err| err.to_string())?;
                Ok(Self)
            }
            Err(error) => Err(error.to_string()),
        }
    }
}

impl TryFrom<(&McpOauthStorage, &str)> for OauthStorageOutcome {
    type Error = String;

    fn try_from((storage, server_id): (&McpOauthStorage, &str)) -> Result<Self, Self::Error> {
        let account = format!("{}:{server_id}", storage.profile);
        let fallback_path = PathBuf::from(StateDirectory(&storage.paths))
            .join("mcp-credentials")
            .join(format!(
                "{}.json",
                SafeStorageName::from(account.as_str()).0
            ));
        let primary = match McpCredentialsRemoved::try_from((&storage.storage, server_id)) {
            Ok(_)
            | Err(McpCredentialStorageError::SafeStorage(
                SafeStorageError::DesktopProcessRequired,
            )) => Ok(()),
            Err(error) => Err(error.to_string()),
        };
        let fallback = match <()>::try_from(RemovedFile(&fallback_path)) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.to_string()),
        };
        primary.and(fallback).map(|()| Self)
    }
}
