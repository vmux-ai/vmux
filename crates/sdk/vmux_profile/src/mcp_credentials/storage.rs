use super::McpOauthCredentials;
use crate::platform::{McpCredentialBackend, McpCredentialPlatform, Platform};
#[cfg(all(
    any(target_os = "macos", target_os = "linux", target_os = "windows"),
    test
))]
use crate::safe_storage::SafeStorageContext;
use crate::{Profile, ProfilePaths};

#[derive(Clone)]
pub struct McpCredentialStorage {
    profile: Profile,
    paths: ProfilePaths,
    backend: McpCredentialBackend,
}

impl McpCredentialStorage {
    pub fn at(profile: Profile, paths: ProfilePaths) -> Self {
        Self {
            backend: Platform::create_backend(&paths),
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

    pub fn load(&self, server: &str) -> Result<Option<McpOauthCredentials>, String> {
        Platform::load_account(&self.backend, &self.paths, &self.account(server))
    }

    pub fn store(&self, server: &str, credentials: &McpOauthCredentials) -> Result<(), String> {
        let bytes = serde_json::to_vec(credentials).map_err(|error| error.to_string())?;
        Platform::store_account(&self.backend, &self.paths, &self.account(server), &bytes)
    }

    pub fn remove(&self, server: &str) -> Result<(), String> {
        Platform::remove_account(&self.backend, &self.paths, &self.account(server))
    }

    fn account(&self, server: &str) -> String {
        format!("{}:{server}", self.profile)
    }
}

impl TryFrom<&[u8]> for McpOauthCredentials {
    type Error = String;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        serde_json::from_slice(bytes).map_err(|error| error.to_string())
    }
}

impl std::fmt::Debug for McpCredentialStorage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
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
