use std::sync::Mutex;

use ring::rand::SecureRandom;
use zeroize::Zeroizing;

use super::{ROOT_KEY_LENGTH, RootKey, SafeStorageContext, SafeStorageError};

const ROOT_HEADER: &[u8] = b"vmux-safe-storage-root-v1\0";
const STATE_VERSION: &[u8] = b"1\n";

static ROOT_IO: Mutex<()> = Mutex::new(());

pub(super) struct RootKeyStore;

struct SafeStorageState<'a> {
    context: &'a SafeStorageContext,
}

#[cfg(test)]
pub(super) trait RootFixture: Send + Sync {
    fn read(&self, silent: bool) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError>;
    fn write(&self, payload: &[u8]) -> Result<(), SafeStorageError>;
    fn exists_silently(&self) -> bool {
        false
    }
}

impl SafeStorageContext {
    pub(super) fn root_key(&self, create: bool) -> Result<RootKey, SafeStorageError> {
        self.require_desktop_process()?;
        #[cfg(any(test, debug_assertions))]
        if self.access.test_session {
            return Ok(RootKey::new([0x56; ROOT_KEY_LENGTH]));
        }

        let mut cached = self
            .access
            .root_key
            .lock()
            .map_err(|_| SafeStorageError::LockPoisoned)?;
        if let Some(key) = cached.as_ref() {
            return Ok(key.duplicate());
        }
        let _io = ROOT_IO.lock().map_err(|_| SafeStorageError::LockPoisoned)?;
        if let Some(payload) = self.read_root(false)? {
            let key = RootKey::try_from(payload.as_slice())?;
            SafeStorageState::new(self).write()?;
            *cached = Some(key.duplicate());
            return Ok(key);
        }
        if !create || SafeStorageState::new(self).exists() {
            return Err(SafeStorageError::MissingRoot);
        }
        let key = RootKeyStore::random()?;
        self.write_root(&RootKeyPayload::from(&key).0)?;
        SafeStorageState::new(self).write()?;
        *cached = Some(key.duplicate());
        Ok(key)
    }

    pub(super) fn root_key_silent(&self) -> Result<Option<RootKey>, SafeStorageError> {
        self.require_desktop_process()?;
        #[cfg(any(test, debug_assertions))]
        if self.access.test_session {
            return Ok(Some(RootKey::new([0x56; ROOT_KEY_LENGTH])));
        }

        let mut cached = self
            .access
            .root_key
            .lock()
            .map_err(|_| SafeStorageError::LockPoisoned)?;
        if let Some(key) = cached.as_ref() {
            return Ok(Some(key.duplicate()));
        }
        let _io = ROOT_IO.lock().map_err(|_| SafeStorageError::LockPoisoned)?;
        let Some(payload) = self.read_root(true)? else {
            if self.root_exists_silently() {
                return Ok(None);
            }
            if SafeStorageState::new(self).exists() {
                return Err(SafeStorageError::MissingRoot);
            }
            return Ok(None);
        };
        let key = RootKey::try_from(payload.as_slice())?;
        *cached = Some(key.duplicate());
        Ok(Some(key))
    }

    fn root_exists_silently(&self) -> bool {
        #[cfg(test)]
        if let Some(fixture) = &self.access.root_fixture {
            return fixture.exists_silently();
        }
        #[cfg(target_os = "macos")]
        {
            RootKeyStore::exists_silently()
        }
        #[cfg(not(target_os = "macos"))]
        false
    }

    fn read_root(&self, silent: bool) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        #[cfg(test)]
        if let Some(fixture) = &self.access.root_fixture {
            return fixture.read(silent);
        }
        #[cfg(target_os = "macos")]
        {
            RootKeyStore::read(self, silent)
        }
        #[cfg(not(target_os = "macos"))]
        Err(SafeStorageError::DesktopProcessRequired)
    }

    fn write_root(&self, payload: &[u8]) -> Result<(), SafeStorageError> {
        #[cfg(test)]
        if let Some(fixture) = &self.access.root_fixture {
            return fixture.write(payload);
        }
        #[cfg(target_os = "macos")]
        {
            RootKeyStore::write(self, payload)
        }
        #[cfg(not(target_os = "macos"))]
        Err(SafeStorageError::DesktopProcessRequired)
    }

    #[cfg(test)]
    fn fixture(directory: std::path::PathBuf, source: std::sync::Arc<dyn RootFixture>) -> Self {
        Self {
            access: std::sync::Arc::new(super::StorageAccess {
                directory,
                test_session: false,
                desktop_process_required: false,
                root_key: Mutex::new(None),
                root_fixture: Some(source),
            }),
        }
    }
}

impl RootKeyStore {
    fn random() -> Result<RootKey, SafeStorageError> {
        let mut bytes = Zeroizing::new([0_u8; ROOT_KEY_LENGTH]);
        ring::rand::SystemRandom::new()
            .fill(bytes.as_mut())
            .map_err(|_| SafeStorageError::Crypto("failed to generate Vmux Safe Storage key"))?;
        Ok(RootKey::new(*bytes))
    }
}

struct RootKeyPayload(Zeroizing<Vec<u8>>);

impl From<&RootKey> for RootKeyPayload {
    fn from(key: &RootKey) -> Self {
        let mut payload = Zeroizing::new(Vec::with_capacity(ROOT_HEADER.len() + ROOT_KEY_LENGTH));
        payload.extend_from_slice(ROOT_HEADER);
        payload.extend_from_slice(key.as_bytes());
        Self(payload)
    }
}

impl TryFrom<&[u8]> for RootKey {
    type Error = SafeStorageError;

    fn try_from(payload: &[u8]) -> Result<Self, Self::Error> {
        let Some(key) = payload.strip_prefix(ROOT_HEADER) else {
            return Err(SafeStorageError::UnsupportedVersion);
        };
        let key: [u8; ROOT_KEY_LENGTH] =
            key.try_into().map_err(|_| SafeStorageError::CorruptRoot)?;
        Ok(Self::new(key))
    }
}

impl<'a> SafeStorageState<'a> {
    fn new(context: &'a SafeStorageContext) -> Self {
        Self { context }
    }

    fn file(&self) -> super::ProtectedFile {
        self.context.protected_file("version")
    }

    fn exists(&self) -> bool {
        if self.file().path().is_file() {
            return true;
        }
        for directory in [
            self.context.directory().join("mcp"),
            self.context.directory().join("vault"),
            self.context.directory().join("account"),
            self.context.directory().join("credentials"),
        ] {
            if crate::driver::fs::ProfileFsDriver::directory_has_entries(&directory) {
                return true;
            }
        }
        false
    }

    fn write(&self) -> Result<(), SafeStorageError> {
        if self.exists() {
            return Ok(());
        }
        self.file().write(STATE_VERSION)
    }
}

#[cfg(test)]
mod tests;
