use super::McpOauthCredentials;
use crate::{Profile, ProfilePaths};

#[cfg(target_os = "macos")]
use crate::safe_storage::{ProtectedFile, SafeStorage, SafeStorageContext, SafeStorageName};

#[cfg(not(target_os = "macos"))]
use crate::driver::fs::ProfileFsDriver;

#[derive(Clone)]
pub struct McpCredentialStorage {
    profile: Profile,
    paths: ProfilePaths,
    #[cfg(target_os = "macos")]
    context: SafeStorageContext,
}

#[cfg(target_os = "macos")]
struct McpCredentialFile {
    context: SafeStorageContext,
    account: String,
    file: ProtectedFile,
}

impl McpCredentialStorage {
    pub fn at(profile: Profile, paths: ProfilePaths) -> Self {
        #[cfg(target_os = "macos")]
        {
            let context = SafeStorageContext::at(paths.application_data());
            Self::with_context(profile, paths, context)
        }
        #[cfg(not(target_os = "macos"))]
        Self { profile, paths }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn with_context(
        profile: Profile,
        paths: ProfilePaths,
        context: SafeStorageContext,
    ) -> Self {
        Self {
            profile,
            paths,
            context,
        }
    }

    pub fn load(&self, server: &str) -> Result<Option<McpOauthCredentials>, String> {
        self.load_account(&self.account(server))
    }

    pub fn store(&self, server: &str, credentials: &McpOauthCredentials) -> Result<(), String> {
        let bytes = serde_json::to_vec(credentials).map_err(|error| error.to_string())?;
        self.store_account(&self.account(server), &bytes)
    }

    pub fn remove(&self, server: &str) -> Result<(), String> {
        self.remove_account(&self.account(server))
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

#[cfg(target_os = "macos")]
impl McpCredentialFile {
    fn new(account: &str, context: SafeStorageContext) -> Self {
        let file = context.protected_file(
            std::path::PathBuf::from("mcp").join(format!("{}.bin", SafeStorageName::of(account))),
        );
        Self {
            context,
            account: account.to_string(),
            file,
        }
    }

    fn load(&self) -> Result<Option<McpOauthCredentials>, String> {
        let Some(envelope) = self.file.read().map_err(|error| error.to_string())? else {
            return Ok(None);
        };
        let plaintext = SafeStorage::open_mcp(&self.context, &self.account, &envelope)
            .map_err(|error| error.to_string())?;
        McpOauthCredentials::try_from(plaintext.as_slice()).map(Some)
    }

    fn store(&self, bytes: &[u8]) -> Result<(), String> {
        let envelope = SafeStorage::seal_mcp(&self.context, &self.account, bytes)
            .map_err(|error| error.to_string())?;
        self.file
            .write(&envelope)
            .map_err(|error| error.to_string())
    }

    fn remove(&self) -> Result<(), String> {
        self.file.remove().map_err(|error| error.to_string())
    }
}

#[cfg(target_os = "macos")]
impl McpCredentialStorage {
    fn load_account(&self, account: &str) -> Result<Option<McpOauthCredentials>, String> {
        McpCredentialFile::new(account, self.context.clone()).load()
    }

    fn store_account(&self, account: &str, bytes: &[u8]) -> Result<(), String> {
        McpOauthCredentials::try_from(bytes)?;
        McpCredentialFile::new(account, self.context.clone()).store(bytes)
    }

    fn remove_account(&self, account: &str) -> Result<(), String> {
        McpCredentialFile::new(account, self.context.clone()).remove()
    }
}

#[cfg(not(target_os = "macos"))]
impl McpCredentialStorage {
    fn load_account(&self, account: &str) -> Result<Option<McpOauthCredentials>, String> {
        let Some(bytes) = ProfileFsDriver::read_optional(&self.path(account))
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        McpOauthCredentials::try_from(bytes.as_slice()).map(Some)
    }

    fn store_account(&self, account: &str, bytes: &[u8]) -> Result<(), String> {
        ProfileFsDriver::write_restricted(&self.path(account), bytes)
    }

    fn remove_account(&self, account: &str) -> Result<(), String> {
        ProfileFsDriver::remove_optional(&self.path(account)).map_err(|error| error.to_string())
    }

    fn path(&self, account: &str) -> std::path::PathBuf {
        self.paths.profile().join("mcp-credentials").join(format!(
            "{}.json",
            crate::safe_storage::SafeStorageName::of(account)
        ))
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
