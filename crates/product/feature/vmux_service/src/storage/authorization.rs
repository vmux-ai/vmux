use std::fmt::Write;
use std::hash::{DefaultHasher, Hasher};
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use vmux_ecs::channel::SpawnSender;
use vmux_transport::{ClientCredential, DeviceId};

use super::file::{PrivateFile, RemoteFs};
use crate::RemotePaths;
use crate::platform::{Host, ServicePlatform};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthorizedDevice {
    pub id: DeviceId,
    pub authorized_at_unix: i64,
}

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
    revoke: SpawnSender<RevokeAuthorization>,
    reset: SpawnSender<ResetAuthorization>,
}

pub(crate) struct RemoteAuthorizationClient<'a>(pub(crate) &'a RemoteAuthorizations);

impl RemoteAuthorizationClient<'_> {
    pub(crate) async fn authenticate(
        &self,
        client_id: DeviceId,
        credential: ClientCredential,
    ) -> std::io::Result<Option<AuthorizationOutcome>> {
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
                .map_err(|_| {
                    std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe,
                        "remote authorization runtime unavailable",
                    )
                })?,
            ClientCredential::Pairing(pairing_token) => self
                .0
                .pair_device
                .send(PairDevice {
                    client_id,
                    pairing_token,
                    response: Some(response),
                })
                .map_err(|_| {
                    std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe,
                        "remote authorization runtime unavailable",
                    )
                })?,
        }
        receiver.await.map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "remote authorization runtime unavailable",
            )
        })?
    }

    pub(crate) async fn authorizes(
        &self,
        client_id: DeviceId,
        device_token: String,
    ) -> std::io::Result<bool> {
        let (response, receiver) = oneshot::channel();
        self.0
            .revalidate
            .send(RevalidateAuthorization {
                client_id,
                device_token,
                response: Some(response),
            })
            .map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "remote authorization runtime unavailable",
                )
            })?;
        receiver.await.map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "remote authorization runtime unavailable",
            )
        })?
    }

    #[allow(dead_code)]
    pub(crate) async fn revoke(&self, client_id: DeviceId) -> std::io::Result<bool> {
        let (response, receiver) = oneshot::channel();
        self.0
            .revoke
            .send(RevokeAuthorization {
                client_id,
                response: Some(response),
            })
            .map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "remote authorization runtime unavailable",
                )
            })?;
        receiver.await.map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "remote authorization runtime unavailable",
            )
        })?
    }

    #[allow(dead_code)]
    pub(crate) async fn reset(&self) -> std::io::Result<()> {
        let (response, receiver) = oneshot::channel();
        self.0
            .reset
            .send(ResetAuthorization {
                response: Some(response),
            })
            .map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "remote authorization runtime unavailable",
                )
            })?;
        receiver.await.map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "remote authorization runtime unavailable",
            )
        })?
    }
}

#[derive(Component)]
pub(crate) struct AuthenticateDevice {
    pub(crate) client_id: DeviceId,
    pub(crate) device_token: String,
    pub(crate) response: Option<oneshot::Sender<std::io::Result<Option<AuthorizationOutcome>>>>,
}

#[derive(Component)]
pub(crate) struct PairDevice {
    pub(crate) client_id: DeviceId,
    pub(crate) pairing_token: String,
    pub(crate) response: Option<oneshot::Sender<std::io::Result<Option<AuthorizationOutcome>>>>,
}

#[derive(Component)]
pub(crate) struct RevalidateAuthorization {
    pub(crate) client_id: DeviceId,
    pub(crate) device_token: String,
    pub(crate) response: Option<oneshot::Sender<std::io::Result<bool>>>,
}

#[derive(Component)]
pub(crate) struct RevokeAuthorization {
    pub(crate) client_id: DeviceId,
    pub(crate) response: Option<oneshot::Sender<std::io::Result<bool>>>,
}

#[derive(Component)]
pub(crate) struct ResetAuthorization {
    pub(crate) response: Option<oneshot::Sender<std::io::Result<()>>>,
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
    pub fn ensure(&self) -> std::io::Result<()> {
        let _ = self.load_or_create()?;
        Ok(())
    }

    pub fn pairing_token(&self) -> std::io::Result<String> {
        Ok(self.load_or_create()?.pairing_token)
    }

    pub fn devices(&self) -> std::io::Result<Vec<AuthorizedDevice>> {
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

    pub fn revoke(&self, client_id: &DeviceId) -> std::io::Result<bool> {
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

    pub fn reset(&self) -> std::io::Result<()> {
        AuthorizationFile::with_lock(&self.0.path, || AuthorizationFile::remove(&self.0.path))
    }

    fn load_or_create(&self) -> std::io::Result<StoredAuthorizations> {
        AuthorizationFile::with_lock(&self.0.path, || self.load_or_create_unlocked())
    }

    fn load_or_create_unlocked(&self) -> std::io::Result<StoredAuthorizations> {
        match AuthorizationFile::read_or_migrate_locked(&self.0.path)? {
            Some((_, file)) => Ok(file),
            None => {
                let file = StoredAuthorizations::new();
                AuthorizationFile::write(&self.0.path, &file)?;
                Ok(file)
            }
        }
    }
}

pub(crate) struct AuthorizationFile(PathBuf);

impl AuthorizationFile {
    pub(crate) fn with_lock<T>(
        path: &Path,
        operation: impl FnOnce() -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        let target = Self(path.to_path_buf());
        let _lock = Host::lock_authorization_file(&target.0)?;
        operation()
    }

    pub(crate) fn read(path: &Path) -> std::io::Result<Option<(u64, StoredAuthorizations)>> {
        let target = Self(path.to_path_buf());
        let bytes = match RemoteFs::read_bounded(&target.0, RemoteFs::MAX_READ_BYTES, false) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let text = std::str::from_utf8(&bytes)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let parsed = ron::from_str(text)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        Ok(Some((Self::fingerprint(&bytes), parsed)))
    }

    pub(crate) fn read_or_migrate_locked(
        path: &Path,
    ) -> std::io::Result<Option<(u64, StoredAuthorizations)>> {
        let target = Self(path.to_path_buf());
        if let Some(loaded) = Self::read(&target.0)? {
            return Ok(Some(loaded));
        }
        if target.0.extension().and_then(|ext| ext.to_str()) != Some("ron") {
            return Ok(None);
        }
        for legacy in [target.0.with_extension(""), target.0.with_extension("json")] {
            let bytes = match RemoteFs::read_bounded(&legacy, RemoteFs::MAX_READ_BYTES, false) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let parsed: StoredAuthorizations = serde_json::from_slice(&bytes)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            let fingerprint = Self::write(&target.0, &parsed)?;
            let mut backup = legacy.as_os_str().to_os_string();
            backup.push(".migrated");
            let _ = std::fs::rename(&legacy, Path::new(&backup));
            return Ok(Some((fingerprint, parsed)));
        }
        Ok(None)
    }

    pub(crate) fn write(path: &Path, file: &StoredAuthorizations) -> std::io::Result<u64> {
        let target = Self(path.to_path_buf());
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let text = format!(
            "{}\n",
            ron::ser::to_string_pretty(file, pretty).map_err(std::io::Error::other)?
        );
        PrivateFile::new(target.0).write(text.as_bytes())?;
        Ok(Self::fingerprint(text.as_bytes()))
    }

    pub(crate) fn remove(path: &Path) -> std::io::Result<()> {
        let target = Self(path.to_path_buf());
        for candidate in [
            target.0.clone(),
            target.0.with_extension(""),
            target.0.with_extension("json"),
        ] {
            if let Err(error) = std::fs::remove_file(&candidate)
                && error.kind() != std::io::ErrorKind::NotFound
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
