use std::path::PathBuf;

use vmux_profile::mcp_credentials::{
    McpCredentialStorage, McpCredentialStorageError, McpOauthCredentials,
};
use vmux_profile::safe_storage::{SafeStorageError, SafeStorageName};
use vmux_profile::{Profile, ProfilePaths};

use crate::platform::ClearedFallbackOauthCredentials;

pub(crate) struct McpOauthStorage {
    profile: Profile,
    paths: ProfilePaths,
    storage: McpCredentialStorage,
}

impl McpOauthStorage {
    pub(crate) fn new(profile: Profile, paths: ProfilePaths) -> Self {
        let storage = McpCredentialStorage::at(profile.clone(), paths.clone());
        Self {
            profile,
            paths,
            storage,
        }
    }

    fn is_desktop_only_error(error: &McpCredentialStorageError) -> bool {
        matches!(
            error,
            McpCredentialStorageError::SafeStorage(SafeStorageError::DesktopProcessRequired)
        )
    }

    fn fallback_path(&self, server_id: &str) -> PathBuf {
        let account = format!("{}:{server_id}", self.profile);
        self.paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(&account)))
    }

    fn read_fallback(&self, server_id: &str) -> Result<Option<McpOauthCredentials>, String> {
        match vmux_tool::io::LocalFs(&self.fallback_path(server_id)).read() {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|err| err.to_string()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    pub(crate) fn load(&self, server_id: &str) -> Result<Option<McpOauthCredentials>, String> {
        match self.storage.load(server_id) {
            Ok(Some(value)) => Ok(Some(value)),
            Ok(None) => self.read_fallback(server_id),
            Err(error) if Self::is_desktop_only_error(&error) => self.read_fallback(server_id),
            Err(error) => Err(error.to_string()),
        }
    }

    pub(crate) fn store(
        &self,
        server_id: &str,
        credentials: &McpOauthCredentials,
    ) -> Result<(), String> {
        match self.storage.store(server_id, credentials) {
            Ok(()) => {
                let _ =
                    ClearedFallbackOauthCredentials::from(self.fallback_path(server_id).as_path());
                Ok(())
            }
            Err(error) if Self::is_desktop_only_error(&error) => {
                let path = self.fallback_path(server_id);
                let bytes = serde_json::to_vec(credentials).map_err(|err| err.to_string())?;
                vmux_tool::io::LocalFs(&path)
                    .write_private(&bytes)
                    .map_err(|err| err.to_string())
            }
            Err(error) => Err(error.to_string()),
        }
    }

    pub(crate) fn remove(&self, server_id: &str) -> Result<(), String> {
        let primary = match self.storage.remove(server_id) {
            Ok(()) => Ok(()),
            Err(error) if Self::is_desktop_only_error(&error) => Ok(()),
            Err(error) => Err(error.to_string()),
        };
        let fallback = match vmux_tool::io::LocalFs(&self.fallback_path(server_id)).remove_file() {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.to_string()),
        };
        primary.and(fallback)
    }
}
