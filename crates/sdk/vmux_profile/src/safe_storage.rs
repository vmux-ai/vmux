use std::env;
use std::error::Error;
use std::fmt::{self, Display, Formatter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cipher::{
    OpenedAccount, OpenedMcp, SafeStorageCipher, SealedAccount, SealedMcp, UnwrappedVaultKey,
    WrappedVaultKey,
};
pub use file::ProtectedFile;
pub(crate) use file::{ProtectedFileBytes, ProtectedFileRemoved, ProtectedFileSaved};
use ring::digest;
use root::{ResolvedRootKey, SilentRootKey};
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

pub struct RootKey(Zeroizing<[u8; ROOT_KEY_LENGTH]>);

pub struct BrowserKey(Zeroizing<[u8; BROWSER_KEY_LENGTH]>);

pub struct DataKey(Zeroizing<[u8; DATA_KEY_LENGTH]>);

pub struct VaultWrappingKey(Zeroizing<[u8; DATA_KEY_LENGTH]>);

impl RootKey {
    fn new(bytes: [u8; ROOT_KEY_LENGTH]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    fn duplicate(&self) -> Self {
        Self::new(*self.0)
    }

    fn as_bytes(&self) -> &[u8; ROOT_KEY_LENGTH] {
        &self.0
    }
}

impl BrowserKey {
    fn new(bytes: [u8; BROWSER_KEY_LENGTH]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; BROWSER_KEY_LENGTH] {
        &self.0
    }
}

impl DataKey {
    fn new(bytes: [u8; DATA_KEY_LENGTH]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    fn as_bytes(&self) -> &[u8; DATA_KEY_LENGTH] {
        &self.0
    }
}

impl VaultWrappingKey {
    fn new(bytes: [u8; DATA_KEY_LENGTH]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    fn as_bytes(&self) -> &[u8; DATA_KEY_LENGTH] {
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

impl SafeStorageContext {
    pub fn current() -> Self {
        Self::at(crate::Paths::current().application_data())
    }

    pub fn at(application_data: PathBuf) -> Self {
        #[cfg(any(test, debug_assertions))]
        let test_session = crate::SessionEnvironment::is_test();
        #[cfg(not(any(test, debug_assertions)))]
        let test_session = false;

        Self::for_environment(application_data, test_session)
    }

    pub(crate) fn for_environment(application_data: PathBuf, test_session: bool) -> Self {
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

    pub fn protected_file(&self, relative: impl AsRef<Path>) -> ProtectedFile {
        ProtectedFile::from((
            self.directory().to_path_buf(),
            self.directory().join(relative),
        ))
    }

    pub(crate) fn directory(&self) -> &Path {
        &self.access.directory
    }

    pub(crate) fn require_desktop_process(&self) -> Result<(), SafeStorageError> {
        if !self.access.desktop_process_required {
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

    #[cfg(test)]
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

impl SafeStorage {
    pub fn browser_key() -> Result<BrowserKey, SafeStorageError> {
        let cipher = Self(SafeStorageContext::current()).cipher(true)?;
        BrowserKey::try_from(&cipher)
    }

    pub(crate) fn seal_mcp(
        context: &SafeStorageContext,
        account: &str,
        plaintext: &[u8],
    ) -> Result<Vec<u8>, SafeStorageError> {
        let cipher = Self(context.clone()).cipher(true)?;
        SealedMcp::try_from((&cipher, account, plaintext)).map(|sealed| sealed.0)
    }

    pub(crate) fn open_mcp(
        context: &SafeStorageContext,
        account: &str,
        ciphertext: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, SafeStorageError> {
        let cipher = Self(context.clone()).cipher(false)?;
        OpenedMcp::try_from((&cipher, account, ciphertext)).map(|opened| opened.0)
    }

    pub(crate) fn seal_account(
        context: &SafeStorageContext,
        scope: &str,
        plaintext: &[u8],
    ) -> Result<Vec<u8>, SafeStorageError> {
        let cipher = Self(context.clone()).cipher(true)?;
        SealedAccount::try_from((&cipher, scope, plaintext)).map(|sealed| sealed.0)
    }

    pub(crate) fn open_account(
        context: &SafeStorageContext,
        scope: &str,
        ciphertext: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, SafeStorageError> {
        let cipher = Self(context.clone()).cipher(false)?;
        OpenedAccount::try_from((&cipher, scope, ciphertext)).map(|opened| opened.0)
    }

    pub(crate) fn open_account_silent(
        context: &SafeStorageContext,
        scope: &str,
        ciphertext: &[u8],
    ) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        let Some(cipher) = Self(context.clone()).cipher_silent()? else {
            return Ok(None);
        };
        OpenedAccount::try_from((&cipher, scope, ciphertext)).map(|opened| Some(opened.0))
    }

    pub fn wrap_vault_key(
        context: &SafeStorageContext,
        vault_id: &str,
        key: &[u8],
    ) -> Result<Vec<u8>, SafeStorageError> {
        let cipher = Self(context.clone()).cipher(true)?;
        WrappedVaultKey::try_from((&cipher, vault_id, key)).map(|wrapped| wrapped.0)
    }

    pub fn unwrap_vault_key(
        context: &SafeStorageContext,
        vault_id: &str,
        ciphertext: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, SafeStorageError> {
        let cipher = Self(context.clone()).cipher(false)?;
        UnwrappedVaultKey::try_from((&cipher, vault_id, ciphertext)).map(|unwrapped| unwrapped.0)
    }

    pub fn unwrap_vault_key_silent(
        context: &SafeStorageContext,
        vault_id: &str,
        ciphertext: &[u8],
    ) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        let Some(cipher) = Self(context.clone()).cipher_silent()? else {
            return Ok(None);
        };
        UnwrappedVaultKey::try_from((&cipher, vault_id, ciphertext))
            .map(|unwrapped| Some(unwrapped.0))
    }

    fn cipher(&self, create: bool) -> Result<SafeStorageCipher, SafeStorageError> {
        let root = ResolvedRootKey::try_from((&self.0, create))?.0;
        Ok(SafeStorageCipher::from(root))
    }

    fn cipher_silent(&self) -> Result<Option<SafeStorageCipher>, SafeStorageError> {
        SilentRootKey::try_from(&self.0).map(|root| root.0.map(SafeStorageCipher::from))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafeStorageName(String);

impl SafeStorageName {
    pub fn of(value: &str) -> String {
        Self::from(value).0
    }
}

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
            SafeStorageName::of("work.dev"),
            SafeStorageName::of("work-dev")
        );
        assert_ne!(
            SafeStorageName::of("linear"),
            SafeStorageName::of("linear.")
        );
        let long_a = format!("https://staging.example.com/{}/a", "segment-".repeat(25));
        let long_b = format!("https://staging.example.com/{}/b", "segment-".repeat(25));
        let name_a = SafeStorageName::of(&long_a);
        let name_b = SafeStorageName::of(&long_b);
        assert_eq!(name_a.len(), 66);
        assert_eq!(name_b.len(), 66);
        assert_ne!(name_a, name_b);
    }
}
