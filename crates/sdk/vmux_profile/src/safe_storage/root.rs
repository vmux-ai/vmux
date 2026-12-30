use ring::rand::{SecureRandom, SystemRandom};
use zeroize::Zeroizing;

use super::file::ProtectedFileSaved;
use super::{ROOT_KEY_LENGTH, RootKey, SafeStorageContext, SafeStorageError};
use crate::platform::{
    DirectoryHasEntries, RootLock, SafeStorageRootData, SafeStorageRootExistsSilently,
    SafeStorageRootWritten,
};

const ROOT_HEADER: &[u8] = b"vmux-safe-storage-root-v1\0";
const STATE_VERSION: &[u8] = b"1\n";

#[cfg(test)]
pub(super) trait RootFixture: Send + Sync {
    fn read(&self, silent: bool) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError>;
    fn write(&self, payload: &[u8]) -> Result<(), SafeStorageError>;
    fn exists_silently(&self) -> bool {
        false
    }
}

struct RootPresentSilently(bool);

impl From<&SafeStorageContext> for RootPresentSilently {
    fn from(context: &SafeStorageContext) -> Self {
        #[cfg(test)]
        if let Some(fixture) = &context.access.root_fixture {
            return Self(fixture.exists_silently());
        }
        #[cfg(not(test))]
        let _ = context;
        Self(SafeStorageRootExistsSilently::from(()).0)
    }
}

struct ReadRootPayload(Option<Zeroizing<Vec<u8>>>);

impl TryFrom<(&SafeStorageContext, bool)> for ReadRootPayload {
    type Error = SafeStorageError;

    fn try_from((context, silent): (&SafeStorageContext, bool)) -> Result<Self, Self::Error> {
        #[cfg(test)]
        if let Some(fixture) = &context.access.root_fixture {
            return fixture.read(silent).map(Self);
        }
        SafeStorageRootData::try_from((context, silent)).map(|data| Self(data.0))
    }
}

struct RootPayloadWritten(());

impl TryFrom<(&SafeStorageContext, &[u8])> for RootPayloadWritten {
    type Error = SafeStorageError;

    fn try_from((context, payload): (&SafeStorageContext, &[u8])) -> Result<Self, Self::Error> {
        #[cfg(test)]
        if let Some(fixture) = &context.access.root_fixture {
            return fixture.write(payload).map(|()| Self(()));
        }
        SafeStorageRootWritten::try_from((context, payload)).map(|_| Self(()))
    }
}

struct RandomRootKey(RootKey);

impl TryFrom<()> for RandomRootKey {
    type Error = SafeStorageError;

    fn try_from((): ()) -> Result<Self, Self::Error> {
        let mut bytes = Zeroizing::new([0_u8; ROOT_KEY_LENGTH]);
        SystemRandom::new()
            .fill(bytes.as_mut())
            .map_err(|_| SafeStorageError::Crypto("failed to generate Vmux Safe Storage key"))?;
        Ok(Self(RootKey(Zeroizing::new(*bytes))))
    }
}

struct SafeStorageInitialized(bool);

impl From<&SafeStorageContext> for SafeStorageInitialized {
    fn from(context: &SafeStorageContext) -> Self {
        if context.protected_file("version").as_ref().is_file() {
            return Self(true);
        }
        for directory in [
            context.directory().join("mcp"),
            context.directory().join("vault"),
            context.directory().join("account"),
            context.directory().join("credentials"),
        ] {
            if DirectoryHasEntries::from(directory.as_path()).0 {
                return Self(true);
            }
        }
        Self(false)
    }
}

struct SafeStorageStateRecorded(());

impl TryFrom<&SafeStorageContext> for SafeStorageStateRecorded {
    type Error = SafeStorageError;

    fn try_from(context: &SafeStorageContext) -> Result<Self, Self::Error> {
        if SafeStorageInitialized::from(context).0 {
            return Ok(Self(()));
        }
        let file = context.protected_file("version");
        ProtectedFileSaved::try_from((&file, STATE_VERSION)).map(|_| Self(()))
    }
}

pub(crate) struct ResolvedRootKey(pub(crate) RootKey);

impl TryFrom<(&SafeStorageContext, bool)> for ResolvedRootKey {
    type Error = SafeStorageError;

    fn try_from((context, create): (&SafeStorageContext, bool)) -> Result<Self, Self::Error> {
        context.require_desktop_process()?;
        #[cfg(any(test, debug_assertions))]
        if context.access.test_session {
            return Ok(Self(RootKey(Zeroizing::new([0x56; ROOT_KEY_LENGTH]))));
        }

        let mut cached = context
            .access
            .root_key
            .lock()
            .map_err(|_| SafeStorageError::LockPoisoned)?;
        if let Some(key) = cached.as_ref() {
            return Ok(Self(key.clone()));
        }
        let _io = RootLock::try_from(context.directory())?.0;
        if let Some(payload) = ReadRootPayload::try_from((context, false))?.0 {
            let key = RootKey::try_from(payload.as_slice())?;
            let _ = SafeStorageStateRecorded::try_from(context)?;
            *cached = Some(key.clone());
            return Ok(Self(key));
        }
        if !create || SafeStorageInitialized::from(context).0 {
            return Err(SafeStorageError::MissingRoot);
        }
        let key = RandomRootKey::try_from(())?.0;
        let _ = RootPayloadWritten::try_from((context, RootKeyPayload::from(&key).0.as_slice()))?;
        let _ = SafeStorageStateRecorded::try_from(context)?;
        *cached = Some(key.clone());
        Ok(Self(key))
    }
}

pub(crate) struct SilentRootKey(pub(crate) Option<RootKey>);

impl TryFrom<&SafeStorageContext> for SilentRootKey {
    type Error = SafeStorageError;

    fn try_from(context: &SafeStorageContext) -> Result<Self, Self::Error> {
        context.require_desktop_process()?;
        #[cfg(any(test, debug_assertions))]
        if context.access.test_session {
            return Ok(Self(Some(RootKey(Zeroizing::new([0x56; ROOT_KEY_LENGTH])))));
        }

        let mut cached = context
            .access
            .root_key
            .lock()
            .map_err(|_| SafeStorageError::LockPoisoned)?;
        if let Some(key) = cached.as_ref() {
            return Ok(Self(Some(key.clone())));
        }
        let _io = RootLock::try_from(context.directory())?.0;
        let Some(payload) = ReadRootPayload::try_from((context, true))?.0 else {
            if RootPresentSilently::from(context).0 {
                return Ok(Self(None));
            }
            if SafeStorageInitialized::from(context).0 {
                return Err(SafeStorageError::MissingRoot);
            }
            return Ok(Self(None));
        };
        let key = RootKey::try_from(payload.as_slice())?;
        *cached = Some(key.clone());
        Ok(Self(Some(key)))
    }
}

struct RootKeyPayload(Zeroizing<Vec<u8>>);

impl From<&RootKey> for RootKeyPayload {
    fn from(key: &RootKey) -> Self {
        let mut payload = Zeroizing::new(Vec::with_capacity(ROOT_HEADER.len() + ROOT_KEY_LENGTH));
        payload.extend_from_slice(ROOT_HEADER);
        payload.extend_from_slice(&*key.0);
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
        Ok(Self(Zeroizing::new(key)))
    }
}

#[cfg(test)]
mod tests;
