use std::path::PathBuf;

use vmux_profile::mcp_credentials::McpOauthCredentials;
use vmux_profile::safe_storage::SafeStorageName;

use crate::McpOauthFlow;

impl McpOauthFlow {
    fn is_desktop_only_error(error: &str) -> bool {
        error.contains("only available to the desktop process")
    }

    fn fallback_path(&self, server_id: &str) -> PathBuf {
        let account = format!("{}:{server_id}", self.profile);
        self.paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(&account)))
    }

    fn read_fallback(&self, server_id: &str) -> Result<Option<McpOauthCredentials>, String> {
        match crate::driver::fs::LocalFs::read(&self.fallback_path(server_id)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|err| err.to_string()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    pub(crate) fn load_credentials(
        &self,
        server_id: &str,
    ) -> Result<Option<McpOauthCredentials>, String> {
        match self.storage.load(server_id) {
            Ok(Some(value)) => Ok(Some(value)),
            Ok(None) => self.read_fallback(server_id),
            Err(error) if Self::is_desktop_only_error(&error) => self.read_fallback(server_id),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn store_credentials(
        &self,
        server_id: &str,
        credentials: &McpOauthCredentials,
    ) -> Result<(), String> {
        match self.storage.store(server_id, credentials) {
            Ok(()) => {
                #[cfg(target_os = "macos")]
                let _ = crate::driver::fs::LocalFs::remove_file(&self.fallback_path(server_id));
                Ok(())
            }
            Err(error) if Self::is_desktop_only_error(&error) => {
                let path = self.fallback_path(server_id);
                let bytes = serde_json::to_vec(credentials).map_err(|err| err.to_string())?;
                crate::driver::fs::LocalFs::write_private(&path, &bytes)
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn remove_credentials(&self, server_id: &str) -> Result<(), String> {
        let primary = match self.storage.remove(server_id) {
            Ok(()) => Ok(()),
            Err(error) if Self::is_desktop_only_error(&error) => Ok(()),
            Err(error) => Err(error),
        };
        let fallback = match crate::driver::fs::LocalFs::remove_file(&self.fallback_path(server_id))
        {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.to_string()),
        };
        primary.and(fallback)
    }
}
