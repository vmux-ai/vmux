use std::fmt::Write;
use std::fs;
use std::hash::{DefaultHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::str;

use bevy_ecs::prelude::Component;
use ring::digest::{SHA256, digest};
use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
pub use vmux_contract::service::AuthorizedDevice;
use vmux_ecs::channel::SpawnSender;
use vmux_path::{BoundedFile, FileCodecError};
use vmux_transport::{ClientCredential, DeviceId};

use super::file::{MAX_REMOTE_READ_BYTES, PrivateFileWritten};
use crate::RemotePaths;
use crate::platform::LockedAuthorizationFile;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AuthorizationOutcome {
    Accepted,
    Paired { device_token: String },
}

#[vmux_ecs::channels]
#[derive(Clone, Component)]
pub(crate) struct RemoteAuthorizations {
    authenticate_device: SpawnSender<AuthenticateDevice>,
    pair_device: SpawnSender<PairDevice>,
    revalidate: SpawnSender<RevalidateAuthorization>,
}

pub(crate) struct RemoteAuthorizationClient<'a>(pub(crate) &'a RemoteAuthorizations);

impl RemoteAuthorizationClient<'_> {
    pub(crate) async fn authenticate(
        &self,
        client_id: DeviceId,
        credential: ClientCredential,
    ) -> io::Result<Option<AuthorizationOutcome>> {
        let unavailable = || {
            io::Error::new(
                io::ErrorKind::BrokenPipe,
                "remote authorization runtime unavailable",
            )
        };
        let (response, receiver) = oneshot::channel();
        match credential {
            ClientCredential::Device(device_token) => self
                .0
                .authenticate_device
                .send(AuthenticateDevice {
                    client_id,
                    device_token,
                    response: Some(response),
                })
                .map_err(|_| unavailable())?,
            ClientCredential::Pairing(pairing_token) => self
                .0
                .pair_device
                .send(PairDevice {
                    client_id,
                    pairing_token,
                    response: Some(response),
                })
                .map_err(|_| unavailable())?,
        }
        receiver.await.map_err(|_| unavailable())?
    }

    pub(crate) async fn authorizes(
        &self,
        client_id: DeviceId,
        device_token: String,
    ) -> io::Result<bool> {
        let unavailable = || {
            io::Error::new(
                io::ErrorKind::BrokenPipe,
                "remote authorization runtime unavailable",
            )
        };
        let (response, receiver) = oneshot::channel();
        self.0
            .revalidate
            .send(RevalidateAuthorization {
                client_id,
                device_token,
                response: Some(response),
            })
            .map_err(|_| unavailable())?;
        receiver.await.map_err(|_| unavailable())?
    }
}

#[derive(Component)]
pub(crate) struct AuthenticateDevice {
    pub(crate) client_id: DeviceId,
    pub(crate) device_token: String,
    pub(crate) response: Option<oneshot::Sender<io::Result<Option<AuthorizationOutcome>>>>,
}

#[derive(Component)]
pub(crate) struct PairDevice {
    pub(crate) client_id: DeviceId,
    pub(crate) pairing_token: String,
    pub(crate) response: Option<oneshot::Sender<io::Result<Option<AuthorizationOutcome>>>>,
}

#[derive(Component)]
pub(crate) struct RevalidateAuthorization {
    pub(crate) client_id: DeviceId,
    pub(crate) device_token: String,
    pub(crate) response: Option<oneshot::Sender<io::Result<bool>>>,
}

#[derive(Clone, Component, Debug)]
pub struct RemoteAuthorizationStore {
    pub path: PathBuf,
}

impl RemoteAuthorizationStore {
    pub fn current() -> Self {
        Self::new(RemotePaths::current().authorizations())
    }

    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

pub struct RemoteAuthorizationStoreIo<'a>(pub &'a RemoteAuthorizationStore);

impl RemoteAuthorizationStoreIo<'_> {
    pub fn ensure(&self) -> io::Result<()> {
        self.load_or_create().map(|_| ())
    }

    pub fn pairing_token(&self) -> io::Result<String> {
        Ok(self.load_or_create()?.pairing_token)
    }

    pub fn devices(&self) -> io::Result<Vec<AuthorizedDevice>> {
        let file = self.load_or_create()?;
        let mut devices = Vec::with_capacity(file.devices.len());
        for device in file.devices {
            devices.push(AuthorizedDevice {
                id: device.id,
                authorized_at_unix: device.authorized_at_unix,
            });
        }
        Ok(devices)
    }

    pub fn revoke(&self, client_id: &DeviceId) -> io::Result<bool> {
        AuthorizationFile::with_lock(&self.0.path, || {
            let mut file = self.load_or_create_unlocked()?;
            let before = file.devices.len();
            file.devices.retain(|device| device.id != *client_id);
            if file.devices.len() == before {
                return Ok(false);
            }
            AuthorizationFile::write(&self.0.path, &file)?;
            Ok(true)
        })
    }

    pub fn reset(&self) -> io::Result<()> {
        AuthorizationFile::with_lock(&self.0.path, || AuthorizationFile::remove(&self.0.path))
    }

    fn load_or_create(&self) -> io::Result<StoredAuthorizations> {
        AuthorizationFile::with_lock(&self.0.path, || self.load_or_create_unlocked())
    }

    fn load_or_create_unlocked(&self) -> io::Result<StoredAuthorizations> {
        if let Some((_, file)) = AuthorizationFile::read_or_migrate_locked(&self.0.path)? {
            return Ok(file);
        }
        let file = StoredAuthorizations::new();
        AuthorizationFile::write(&self.0.path, &file)?;
        Ok(file)
    }
}

pub(crate) struct AuthorizationFile(PathBuf);

impl AuthorizationFile {
    pub(crate) fn with_lock<T>(
        path: &Path,
        operation: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        let target = Self(path.to_path_buf());
        let _lock = LockedAuthorizationFile::try_from(target.0.as_path())?.0;
        operation()
    }

    pub(crate) fn read(path: &Path) -> io::Result<Option<(u64, StoredAuthorizations)>> {
        let target = Self(path.to_path_buf());
        BoundedFile::read_optional_decoded(&target.0, MAX_REMOTE_READ_BYTES, |bytes| {
            let text =
                str::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            let parsed =
                ron::from_str(text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            Ok((Self::fingerprint(bytes), parsed))
        })
        .map_err(|error| match error {
            FileCodecError::Io(error)
            | FileCodecError::Decode(error)
            | FileCodecError::Encode(error) => error,
        })
    }

    pub(crate) fn read_or_migrate_locked(
        path: &Path,
    ) -> io::Result<Option<(u64, StoredAuthorizations)>> {
        let target = Self(path.to_path_buf());
        if let Some(loaded) = Self::read(&target.0)? {
            return Ok(Some(loaded));
        }
        if target.0.extension().and_then(|ext| ext.to_str()) != Some("ron") {
            return Ok(None);
        }
        for legacy in [target.0.with_extension(""), target.0.with_extension("json")] {
            let Some(parsed) =
                BoundedFile::read_optional_decoded(&legacy, MAX_REMOTE_READ_BYTES, |bytes| {
                    serde_json::from_slice::<StoredAuthorizations>(bytes)
                })
                .map_err(|error| match error {
                    FileCodecError::Io(error) => error,
                    FileCodecError::Decode(error) | FileCodecError::Encode(error) => {
                        io::Error::new(io::ErrorKind::InvalidData, error)
                    }
                })?
            else {
                continue;
            };
            let fingerprint = Self::write(&target.0, &parsed)?;
            let mut backup = legacy.as_os_str().to_os_string();
            backup.push(".migrated");
            let _ = fs::rename(&legacy, Path::new(&backup));
            return Ok(Some((fingerprint, parsed)));
        }
        Ok(None)
    }

    pub(crate) fn write(path: &Path, file: &StoredAuthorizations) -> io::Result<u64> {
        let target = Self(path.to_path_buf());
        let pretty = PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let text = format!(
            "{}\n",
            ser::to_string_pretty(file, pretty).map_err(io::Error::other)?
        );
        let _ = PrivateFileWritten::try_from((target.0.as_path(), text.as_bytes()))?;
        Ok(Self::fingerprint(text.as_bytes()))
    }

    pub(crate) fn remove(path: &Path) -> io::Result<()> {
        let target = Self(path.to_path_buf());
        for candidate in [
            target.0.clone(),
            target.0.with_extension(""),
            target.0.with_extension("json"),
        ] {
            if let Err(error) = fs::remove_file(&candidate)
                && error.kind() != io::ErrorKind::NotFound
            {
                return Err(error);
            }
        }
        Ok(())
    }

    fn fingerprint(bytes: &[u8]) -> u64 {
        let mut hasher = DefaultHasher::new();
        hasher.write(bytes);
        hasher.finish()
    }
}

pub(crate) struct Token(pub(crate) String);

impl Token {
    pub(crate) fn generate() -> String {
        Self(format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ))
        .0
    }

    pub(crate) fn secure_eq(left: &str, right: &str) -> bool {
        if left.len() != right.len() {
            return false;
        }
        let mut difference = 0_u8;
        for (left, right) in left.bytes().zip(right.bytes()) {
            difference |= left ^ right;
        }
        difference == 0
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct StoredAuthorizations {
    pub(crate) version: u32,
    pub(crate) pairing_token: String,
    pub(crate) devices: Vec<StoredDevice>,
}

impl StoredAuthorizations {
    pub(crate) fn new() -> Self {
        Self {
            version: 1,
            pairing_token: Token::generate(),
            devices: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct StoredDevice {
    pub(crate) id: DeviceId,
    pub(crate) token_hash: TokenHash,
    pub(crate) authorized_at_unix: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(transparent)]
pub(crate) struct TokenHash(String);

impl TokenHash {
    pub(crate) fn of(token: &str) -> Self {
        let hash = digest(&SHA256, token.as_bytes());
        let mut encoded = String::with_capacity(hash.as_ref().len() * 2);
        for byte in hash.as_ref() {
            let _ = write!(encoded, "{byte:02x}");
        }
        Self(encoded)
    }

    pub(crate) fn matches(&self, token: &str) -> bool {
        Token::secure_eq(&self.0, &Self::of(token).0)
    }
}
