use ring::rand::{SecureRandom, SystemRandom};
use zeroize::Zeroizing;

use super::{ROOT_KEY_LENGTH, RootKey, SafeStorageContext, SafeStorageError};
use crate::platform::{
    DirectoryHasEntries, RootLock, SafeStorageRootData, SafeStorageRootExistsSilently,
    SafeStorageRootWritten,
};

const ROOT_HEADER: &[u8] = b"vmux-safe-storage-root-v1\0";
const STATE_VERSION: &[u8] = b"1\n";

pub(super) struct RootKeyStore {
    context: SafeStorageContext,
}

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

impl RootKeyStore {
    pub(super) fn new(context: SafeStorageContext) -> Self {
        Self { context }
    }

    pub(super) fn root_key(&self, create: bool) -> Result<RootKey, SafeStorageError> {
        self.context.require_desktop_process()?;
        #[cfg(any(test, debug_assertions))]
        if self.context.access.test_session {
            return Ok(RootKey::new([0x56; ROOT_KEY_LENGTH]));
        }

        let mut cached = self
            .context
            .access
            .root_key
            .lock()
            .map_err(|_| SafeStorageError::LockPoisoned)?;
        if let Some(key) = cached.as_ref() {
            return Ok(key.duplicate());
        }
        let _io = RootLock::try_from(self.context.directory())?.0;
        if let Some(payload) = self.read_root(false)? {
            let key = RootKey::try_from(payload.as_slice())?;
            SafeStorageState::new(&self.context).write()?;
            *cached = Some(key.duplicate());
            return Ok(key);
        }
        if !create || SafeStorageState::new(&self.context).exists() {
            return Err(SafeStorageError::MissingRoot);
        }
        let key = Self::random()?;
        self.write_root(&RootKeyPayload::from(&key).0)?;
        SafeStorageState::new(&self.context).write()?;
        *cached = Some(key.duplicate());
        Ok(key)
    }

    pub(super) fn root_key_silent(&self) -> Result<Option<RootKey>, SafeStorageError> {
        self.context.require_desktop_process()?;
        #[cfg(any(test, debug_assertions))]
        if self.context.access.test_session {
            return Ok(Some(RootKey::new([0x56; ROOT_KEY_LENGTH])));
        }

        let mut cached = self
            .context
            .access
            .root_key
            .lock()
            .map_err(|_| SafeStorageError::LockPoisoned)?;
        if let Some(key) = cached.as_ref() {
            return Ok(Some(key.duplicate()));
        }
        let _io = RootLock::try_from(self.context.directory())?.0;
        let Some(payload) = self.read_root(true)? else {
            if self.root_exists_silently() {
                return Ok(None);
            }
            if SafeStorageState::new(&self.context).exists() {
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
        if let Some(fixture) = &self.context.access.root_fixture {
            return fixture.exists_silently();
        }
        SafeStorageRootExistsSilently::from(()).0
    }

    fn read_root(&self, silent: bool) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        #[cfg(test)]
        if let Some(fixture) = &self.context.access.root_fixture {
            return fixture.read(silent);
        }
        SafeStorageRootData::try_from((&self.context, silent)).map(|data| data.0)
    }

    fn write_root(&self, payload: &[u8]) -> Result<(), SafeStorageError> {
        #[cfg(test)]
        if let Some(fixture) = &self.context.access.root_fixture {
            return fixture.write(payload);
        }
        SafeStorageRootWritten::try_from((&self.context, payload)).map(|_| ())
    }

    fn random() -> Result<RootKey, SafeStorageError> {
        let mut bytes = Zeroizing::new([0_u8; ROOT_KEY_LENGTH]);
        SystemRandom::new()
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
            if DirectoryHasEntries::from(directory.as_path()).0 {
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
