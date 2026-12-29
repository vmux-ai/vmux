use std::error::Error;
use std::fmt;
use std::path::PathBuf;

use zeroize::Zeroizing;

use crate::safe_storage::{
    ProtectedFile, ProtectedFileBytes, ProtectedFileSaved, SafeStorage, SafeStorageContext,
    SafeStorageError, SafeStorageName,
};
use crate::{Paths, Profile};

#[derive(Debug)]
pub enum CredentialStoreError {
    AccountEncoding(String),
    SafeStorage(SafeStorageError),
}

impl fmt::Display for CredentialStoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AccountEncoding(detail) => formatter.write_str(detail),
            Self::SafeStorage(error) => error.fmt(formatter),
        }
    }
}

impl Error for CredentialStoreError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::SafeStorage(error) => Some(error),
            Self::AccountEncoding(_) => None,
        }
    }
}

impl From<SafeStorageError> for CredentialStoreError {
    fn from(error: SafeStorageError) -> Self {
        Self::SafeStorage(error)
    }
}

pub struct CredentialStore {
    profile: Profile,
    namespace: String,
    context: SafeStorageContext,
}

impl CredentialStore {
    pub fn current(namespace: &str) -> Self {
        Self::at(
            Profile::current(),
            Paths::current().application_data(),
            namespace,
        )
    }

    pub fn at(profile: Profile, application_data: PathBuf, namespace: &str) -> Self {
        Self {
            profile,
            namespace: namespace.into(),
            context: SafeStorageContext::at(application_data),
        }
    }

    pub fn read(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, CredentialStoreError> {
        let account = self.account(name)?;
        let file = self.file(&account);
        let Some(envelope) = ProtectedFileBytes::try_from(&file)?.0 else {
            return Ok(None);
        };
        SafeStorage::open_mcp(&self.context, &account, &envelope)
            .map(Some)
            .map_err(CredentialStoreError::from)
    }

    pub fn write(&self, name: &str, value: &[u8]) -> Result<(), CredentialStoreError> {
        let account = self.account(name)?;
        let envelope = SafeStorage::seal_mcp(&self.context, &account, value)?;
        let file = self.file(&account);
        ProtectedFileSaved::try_from((&file, envelope.as_slice()))
            .map(|_| ())
            .map_err(CredentialStoreError::from)
    }

    fn account(&self, name: &str) -> Result<String, CredentialStoreError> {
        serde_json::to_string(&(self.profile.id(), &self.namespace, name))
            .map_err(|error| CredentialStoreError::AccountEncoding(error.to_string()))
    }

    fn file(&self, account: &str) -> ProtectedFile {
        self.context.protected_file(
            PathBuf::from("credentials").join(format!("{}.bin", SafeStorageName::of(account))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_keys_are_encrypted_and_bound_to_the_profile_and_provider_namespace() {
        let fixture = tempfile::tempdir().unwrap();
        let mut store = CredentialStore::current("acp");
        store.profile = Profile::named("test-profile");
        store.context = SafeStorageContext::for_environment(fixture.path().to_path_buf(), true);
        store.write("agent", b"private-test-api-key").unwrap();
        assert_eq!(
            &*store.read("agent").unwrap().unwrap(),
            b"private-test-api-key"
        );
        let account = store.account("agent").unwrap();
        let file = store.file(&account);
        let envelope = ProtectedFileBytes::try_from(&file).unwrap().0.unwrap();
        assert!(
            !envelope
                .windows(b"private-test-api-key".len())
                .any(|window| window == b"private-test-api-key")
        );
        store.profile = Profile::named("another-profile");
        let other = store.account("agent").unwrap();
        let other_file = store.file(&other);
        ProtectedFileSaved::try_from((&other_file, envelope.as_slice())).unwrap();
        assert!(store.read("agent").is_err());
    }
}
