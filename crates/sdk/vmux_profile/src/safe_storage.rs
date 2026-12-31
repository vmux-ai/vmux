use std::env;
use std::error::Error;
use std::fmt::{self, Display, Formatter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub(crate) use cipher::{OpenedAccount, OpenedMcp, SealedAccount, SealedMcp};
pub use cipher::{SafeStorageCipher, UnwrappedVaultKey, WrappedVaultKey};
pub use file::{ProtectedFile, ProtectedFileBytes, ProtectedFileRemoved, ProtectedFileSaved};
use ring::digest;
pub(crate) use root::ResolvedRootKey;
pub use root::SilentRootKey;
use zeroize::Zeroizing;

mod cipher;
mod file;
mod root;

const ROOT_KEY_LENGTH: usize = 32;
const BROWSER_KEY_LENGTH: usize = 16;
const DATA_KEY_LENGTH: usize = 32;

#[derive(Debug)]
pub enum SafeStorageError {
    MissingRoot,
    KeychainDenied(String),
    CorruptEnvelope,
    CorruptRoot,
    UnsupportedVersion,
    InvalidKeyLength {
        key: &'static str,
        expected: usize,
        actual: usize,
    },
    Io(String),
    Crypto(&'static str),
    DesktopProcessRequired,
    LockPoisoned,
}

impl Display for SafeStorageError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingRoot => formatter.write_str(
                "Vmux Safe Storage root key is missing; sign in again and recover encrypted Vaults",
            ),
            Self::KeychainDenied(error) => formatter.write_str(error),
            Self::CorruptEnvelope => formatter.write_str("Vmux Safe Storage data is corrupt"),
            Self::CorruptRoot => formatter.write_str("Vmux Safe Storage root key is corrupt"),
            Self::UnsupportedVersion => {
                formatter.write_str("Vmux Safe Storage data has an unsupported version")
            }
            Self::InvalidKeyLength {
                key,
                expected,
                actual,
            } => write!(
                formatter,
                "invalid {key} length: expected {expected} bytes, got {actual}"
            ),
            Self::Io(error) => formatter.write_str(error),
            Self::Crypto(error) => formatter.write_str(error),
            Self::DesktopProcessRequired => {
                formatter.write_str("Vmux Safe Storage is only available to the desktop process")
            }
            Self::LockPoisoned => formatter.write_str("Vmux Safe Storage lock is poisoned"),
        }
    }
}

impl Error for SafeStorageError {}

#[derive(Clone)]
pub struct RootKey(Zeroizing<[u8; ROOT_KEY_LENGTH]>);

pub struct BrowserKey(Zeroizing<[u8; BROWSER_KEY_LENGTH]>);

pub struct DataKey(Zeroizing<[u8; DATA_KEY_LENGTH]>);

pub struct VaultWrappingKey(Zeroizing<[u8; DATA_KEY_LENGTH]>);

impl AsRef<[u8; BROWSER_KEY_LENGTH]> for BrowserKey {
    fn as_ref(&self) -> &[u8; BROWSER_KEY_LENGTH] {
        &self.0
    }
}

#[derive(Clone)]
pub struct SafeStorageContext {
    access: Arc<StorageAccess>,
}

struct StorageAccess {
    directory: PathBuf,
    #[cfg(any(test, debug_assertions))]
    test_session: bool,
    desktop_process_required: bool,
    root_key: Mutex<Option<RootKey>>,
    #[cfg(test)]
    root_fixture: Option<Arc<dyn root::RootFixture>>,
}

impl Default for SafeStorageContext {
    fn default() -> Self {
        Self::from(crate::Paths::current().application_data())
    }
}

impl From<PathBuf> for SafeStorageContext {
    fn from(application_data: PathBuf) -> Self {
        #[cfg(any(test, debug_assertions))]
        let test_session = crate::SessionEnvironment::from(()).test;
        #[cfg(not(any(test, debug_assertions)))]
        let test_session = false;

        Self::from((application_data, test_session))
    }
}

impl From<(PathBuf, bool)> for SafeStorageContext {
    fn from((application_data, test_session): (PathBuf, bool)) -> Self {
        let directory = if test_session {
            application_data.join("safe-storage-test")
        } else {
            application_data.join("safe-storage")
        };
        Self {
            access: Arc::new(StorageAccess {
                directory,
                #[cfg(any(test, debug_assertions))]
                test_session,
                desktop_process_required: !test_session,
                root_key: Mutex::new(None),
                #[cfg(test)]
                root_fixture: None,
            }),
        }
    }
}

impl AsRef<Path> for SafeStorageContext {
    fn as_ref(&self) -> &Path {
        &self.access.directory
    }
}

impl<P: AsRef<Path>> From<(&SafeStorageContext, P)> for ProtectedFile {
    fn from((context, relative): (&SafeStorageContext, P)) -> Self {
        let directory = context.as_ref();
        Self::from((directory.to_path_buf(), directory.join(relative)))
    }
}

impl TryFrom<&SafeStorageContext> for () {
    type Error = SafeStorageError;

    fn try_from(context: &SafeStorageContext) -> Result<Self, Self::Error> {
        if !context.access.desktop_process_required {
            return Ok(());
        }
        let executable = env::current_exe().map_err(|error| {
            SafeStorageError::Io(format!("failed to find current executable: {error}"))
        })?;
        if executable
            .file_stem()
            .and_then(|name| name.to_str())
            .is_some_and(|stem| stem.eq_ignore_ascii_case("vmux_desktop"))
        {
            return Ok(());
        }
        Err(SafeStorageError::DesktopProcessRequired)
    }
}

#[cfg(test)]
impl SafeStorageContext {
    fn fixture(directory: PathBuf, source: Arc<dyn root::RootFixture>) -> Self {
        Self {
            access: Arc::new(StorageAccess {
                directory,
                test_session: false,
                desktop_process_required: false,
                root_key: Mutex::new(None),
                root_fixture: Some(source),
            }),
        }
    }
}

pub struct SafeStorage(SafeStorageContext);

impl TryFrom<()> for BrowserKey {
    type Error = SafeStorageError;

    fn try_from((): ()) -> Result<Self, Self::Error> {
        let storage = SafeStorage(SafeStorageContext::default());
        let cipher = SafeStorageCipher::from(ResolvedRootKey::try_from((&storage.0, true))?.0);
        Self::try_from(&cipher)
    }
}

impl TryFrom<(&SafeStorageContext, &str, &[u8])> for SealedMcp {
    type Error = SafeStorageError;

    fn try_from(
        (context, account, plaintext): (&SafeStorageContext, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let cipher = SafeStorageCipher::from(ResolvedRootKey::try_from((context, true))?.0);
        Self::try_from((&cipher, account, plaintext))
    }
}

impl TryFrom<(&SafeStorageContext, &str, &[u8])> for OpenedMcp {
    type Error = SafeStorageError;

    fn try_from(
        (context, account, ciphertext): (&SafeStorageContext, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let cipher = SafeStorageCipher::from(ResolvedRootKey::try_from((context, false))?.0);
        Self::try_from((&cipher, account, ciphertext))
    }
}

impl TryFrom<(&SafeStorageContext, &str, &[u8])> for WrappedVaultKey {
    type Error = SafeStorageError;

    fn try_from(
        (context, vault_id, key): (&SafeStorageContext, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let cipher = SafeStorageCipher::from(ResolvedRootKey::try_from((context, true))?.0);
        Self::try_from((&cipher, vault_id, key))
    }
}

impl TryFrom<(&SafeStorageContext, &str, &[u8])> for UnwrappedVaultKey {
    type Error = SafeStorageError;

    fn try_from(
        (context, vault_id, ciphertext): (&SafeStorageContext, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let cipher = SafeStorageCipher::from(ResolvedRootKey::try_from((context, false))?.0);
        Self::try_from((&cipher, vault_id, ciphertext))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafeStorageName(pub String);

impl From<&str> for SafeStorageName {
    fn from(value: &str) -> Self {
        let digest = (value.len() > 100).then(|| digest::digest(&digest::SHA256, value.as_bytes()));
        let (prefix, bytes): (&str, &[u8]) = match &digest {
            Some(d) => ("h_", d.as_ref()),
            None => ("", value.as_bytes()),
        };
        let mut out = String::with_capacity(prefix.len() + bytes.len() * 2);
        out.push_str(prefix);
        bytes.iter().for_each(|b| {
            let _ = write!(&mut out, "{b:02x}");
        });
        Self(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_names_are_injective_for_path_punctuation() {
        assert_ne!(
            SafeStorageName::from("work.dev").0,
            SafeStorageName::from("work-dev").0
        );
        assert_ne!(
            SafeStorageName::from("linear").0,
            SafeStorageName::from("linear.").0
        );
        let long_a = format!("https://staging.example.com/{}/a", "segment-".repeat(25));
        let long_b = format!("https://staging.example.com/{}/b", "segment-".repeat(25));
        let name_a = SafeStorageName::from(long_a.as_str()).0;
        let name_b = SafeStorageName::from(long_b.as_str()).0;
        assert_eq!(name_a.len(), 66);
        assert_eq!(name_b.len(), 66);
        assert_ne!(name_a, name_b);
    }
}
