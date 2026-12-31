use std::error::Error;
use std::fmt;
use std::path::PathBuf;

use zeroize::Zeroizing;

use crate::safe_storage::{
    OpenedMcp, ProtectedFile, ProtectedFileBytes, ProtectedFileSaved, SafeStorageContext,
    SafeStorageError, SafeStorageName, SealedMcp,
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

impl From<&str> for CredentialStore {
    fn from(namespace: &str) -> Self {
        Self::from((
            Profile::current(),
            Paths::current().application_data(),
            namespace,
        ))
    }
}

impl From<(Profile, PathBuf, &str)> for CredentialStore {
    fn from((profile, application_data, namespace): (Profile, PathBuf, &str)) -> Self {
        Self {
            profile,
            namespace: namespace.into(),
            context: SafeStorageContext::from(application_data),
        }
    }
}

pub struct CredentialValue(pub Option<Zeroizing<Vec<u8>>>);

impl TryFrom<(&CredentialStore, &str)> for CredentialValue {
    type Error = CredentialStoreError;

    fn try_from((store, name): (&CredentialStore, &str)) -> Result<Self, Self::Error> {
        let account = CredentialAccount::try_from((store, name))?.0;
        let file = ProtectedFile::from((store, account.as_str()));
        let Some(envelope) = ProtectedFileBytes::try_from(&file)?.0 else {
            return Ok(Self(None));
        };
        OpenedMcp::try_from((&store.context, account.as_str(), envelope.as_slice()))
            .map(|opened| Self(Some(opened.0)))
            .map_err(CredentialStoreError::from)
    }
}

pub struct CredentialWritten;

impl TryFrom<(&CredentialStore, &str, &[u8])> for CredentialWritten {
    type Error = CredentialStoreError;

    fn try_from(
        (store, name, value): (&CredentialStore, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let account = CredentialAccount::try_from((store, name))?.0;
        let envelope = SealedMcp::try_from((&store.context, account.as_str(), value))?.0;
        let file = ProtectedFile::from((store, account.as_str()));
        ProtectedFileSaved::try_from((&file, envelope.as_slice()))
            .map(|_| Self)
            .map_err(CredentialStoreError::from)
    }
}

struct CredentialAccount(String);

impl TryFrom<(&CredentialStore, &str)> for CredentialAccount {
    type Error = CredentialStoreError;

    fn try_from((store, name): (&CredentialStore, &str)) -> Result<Self, Self::Error> {
        serde_json::to_string(&(store.profile.id(), &store.namespace, name))
            .map(Self)
            .map_err(|error| CredentialStoreError::AccountEncoding(error.to_string()))
    }
}

impl From<(&CredentialStore, &str)> for ProtectedFile {
    fn from((store, account): (&CredentialStore, &str)) -> Self {
        Self::from((
            &store.context,
            PathBuf::from("credentials").join(format!("{}.bin", SafeStorageName::from(account).0)),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_keys_are_encrypted_and_bound_to_the_profile_and_provider_namespace() {
        let fixture = tempfile::tempdir().unwrap();
        let mut store = CredentialStore::from("acp");
        store.profile = Profile::named("test-profile");
        store.context = SafeStorageContext::from((fixture.path().to_path_buf(), true));
        let _ = CredentialWritten::try_from((&store, "agent", b"private-test-api-key".as_slice()))
            .unwrap();
        assert_eq!(
            &*CredentialValue::try_from((&store, "agent"))
                .unwrap()
                .0
                .unwrap(),
            b"private-test-api-key"
        );
        let account = CredentialAccount::try_from((&store, "agent")).unwrap().0;
        let file = ProtectedFile::from((&store, account.as_str()));
        let envelope = ProtectedFileBytes::try_from(&file).unwrap().0.unwrap();
        assert!(
            !envelope
                .windows(b"private-test-api-key".len())
                .any(|window| window == b"private-test-api-key")
        );
        store.profile = Profile::named("another-profile");
        let other = CredentialAccount::try_from((&store, "agent")).unwrap().0;
        let other_file = ProtectedFile::from((&store, other.as_str()));
        ProtectedFileSaved::try_from((&other_file, envelope.as_slice())).unwrap();
        assert!(CredentialValue::try_from((&store, "agent")).is_err());
    }
}
