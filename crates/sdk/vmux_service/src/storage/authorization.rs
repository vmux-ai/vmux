use std::fmt::Write;
use std::fs;
use std::future::{Future, IntoFuture};
use std::hash::{DefaultHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::str;

use bevy_ecs::prelude::Component;
use ring::digest::{SHA256, digest};
use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use vmux_ecs::channel::SpawnSender;
use vmux_path::{BoundedRegular, FileCodecError};
pub use vmux_transport::service_contract::AuthorizedDevice;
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

pub(crate) struct AuthenticateRequest<'a> {
    pub(crate) client: RemoteAuthorizationClient<'a>,
    pub(crate) client_id: DeviceId,
    pub(crate) credential: ClientCredential,
}

impl<'a> IntoFuture for AuthenticateRequest<'a> {
    type Output = io::Result<Option<AuthorizationOutcome>>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let unavailable = || {
                io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "remote authorization runtime unavailable",
                )
            };
            let (response, receiver) = oneshot::channel();
            match self.credential {
                ClientCredential::Device(device_token) => self
                    .client
                    .0
                    .authenticate_device
                    .send(AuthenticateDevice {
                        client_id: self.client_id,
                        device_token,
                        response: Some(response),
                    })
                    .map_err(|_| unavailable())?,
                ClientCredential::Pairing(pairing_token) => self
                    .client
                    .0
                    .pair_device
                    .send(PairDevice {
                        client_id: self.client_id,
                        pairing_token,
                        response: Some(response),
                    })
                    .map_err(|_| unavailable())?,
            }
            receiver.await.map_err(|_| unavailable())?
        })
    }
}

pub(crate) struct RevalidateRequest<'a> {
    pub(crate) client: RemoteAuthorizationClient<'a>,
    pub(crate) client_id: DeviceId,
    pub(crate) device_token: String,
}

impl<'a> IntoFuture for RevalidateRequest<'a> {
    type Output = io::Result<bool>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let unavailable = || {
                io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "remote authorization runtime unavailable",
                )
            };
            let (response, receiver) = oneshot::channel();
            self.client
                .0
                .revalidate
                .send(RevalidateAuthorization {
                    client_id: self.client_id,
                    device_token: self.device_token,
                    response: Some(response),
                })
                .map_err(|_| unavailable())?;
            receiver.await.map_err(|_| unavailable())?
        })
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

impl Default for RemoteAuthorizationStore {
    fn default() -> Self {
        Self::from(RemotePaths::default().authorizations)
    }
}

impl<P: Into<PathBuf>> From<P> for RemoteAuthorizationStore {
    fn from(path: P) -> Self {
        Self { path: path.into() }
    }
}

pub struct RemoteAuthorizationStoreIo<'a>(pub &'a RemoteAuthorizationStore);

impl TryFrom<&RemoteAuthorizationStoreIo<'_>> for StoredAuthorizations {
    type Error = io::Error;

    fn try_from(store: &RemoteAuthorizationStoreIo<'_>) -> io::Result<Self> {
        let _lock = LockedAuthorizationFile::try_from(store.0.path.as_path())?.0;
        Self::try_from(&AuthorizationFile(store.0.path.clone()))
    }
}

impl TryFrom<&RemoteAuthorizationStoreIo<'_>> for String {
    type Error = io::Error;

    fn try_from(store: &RemoteAuthorizationStoreIo<'_>) -> io::Result<Self> {
        Ok(StoredAuthorizations::try_from(store)?.pairing_token)
    }
}

impl TryFrom<&RemoteAuthorizationStoreIo<'_>> for Vec<AuthorizedDevice> {
    type Error = io::Error;

    fn try_from(store: &RemoteAuthorizationStoreIo<'_>) -> io::Result<Self> {
        let file = StoredAuthorizations::try_from(store)?;
        let mut devices = Self::with_capacity(file.devices.len());
        for device in file.devices {
            devices.push(AuthorizedDevice {
                id: device.id,
                authorized_at_unix: device.authorized_at_unix,
            });
        }
        Ok(devices)
    }
}

impl TryFrom<&RemoteAuthorizationStoreIo<'_>> for () {
    type Error = io::Error;

    fn try_from(store: &RemoteAuthorizationStoreIo<'_>) -> io::Result<Self> {
        let _lock = LockedAuthorizationFile::try_from(store.0.path.as_path())?.0;
        Self::try_from(&AuthorizationFile(store.0.path.clone()))
    }
}

pub type RevokeDeviceFn<'a> = Box<dyn FnOnce(&DeviceId) -> io::Result<bool> + 'a>;

impl<'a> From<&'a RemoteAuthorizationStoreIo<'a>> for RevokeDeviceFn<'a> {
    fn from(store: &'a RemoteAuthorizationStoreIo<'a>) -> Self {
        Box::new(move |client_id| {
            let _lock = LockedAuthorizationFile::try_from(store.0.path.as_path())?.0;
            let file_ref = AuthorizationFile(store.0.path.clone());
            let mut file = StoredAuthorizations::try_from(&file_ref)?;
            let before = file.devices.len();
            file.devices.retain(|device| device.id != *client_id);
            if file.devices.len() == before {
                return Ok(false);
            }
            let _ = AuthorizationWriteFn::from(&file_ref)(&file)?;
            Ok(true)
        })
    }
}

#[cfg(test)]
impl RemoteAuthorizationStoreIo<'_> {
    pub fn ensure(&self) -> io::Result<()> {
        StoredAuthorizations::try_from(self).map(|_| ())
    }
}

pub(crate) struct AuthorizationFile(pub(crate) PathBuf);

impl TryFrom<&AuthorizationFile> for StoredAuthorizations {
    type Error = io::Error;

    fn try_from(target: &AuthorizationFile) -> io::Result<Self> {
        if let Some((_, file)) =
            Option::<(u64, Self)>::try_from(AuthorizationFile(target.0.clone()))?
        {
            return Ok(file);
        }
        let file = Self::default();
        let _ = AuthorizationWriteFn::from(target)(&file)?;
        Ok(file)
    }
}

impl TryFrom<&AuthorizationFile> for () {
    type Error = io::Error;

    fn try_from(target: &AuthorizationFile) -> io::Result<Self> {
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
}

impl TryFrom<&AuthorizationFile> for Option<(u64, StoredAuthorizations)> {
    type Error = io::Error;

    fn try_from(target: &AuthorizationFile) -> io::Result<Self> {
        Option::<Vec<u8>>::try_from(BoundedRegular(target.0.as_ref(), MAX_REMOTE_READ_BYTES))
            .map_err(FileCodecError::Io)
            .and_then(|opt| {
                opt.map(|bytes| {
                    let bytes: &[u8] = &bytes;
                    ({
                        let text = str::from_utf8(bytes)
                            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                        let parsed = ron::from_str(text)
                            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                        let mut hasher = DefaultHasher::new();
                        hasher.write(bytes);
                        Ok((hasher.finish(), parsed))
                    })
                    .map_err(FileCodecError::Decode)
                })
                .transpose()
            })
            .map_err(|error| match error {
                FileCodecError::Io(error)
                | FileCodecError::Decode(error)
                | FileCodecError::Encode(error) => error,
            })
    }
}

impl TryFrom<AuthorizationFile> for Option<(u64, StoredAuthorizations)> {
    type Error = io::Error;

    fn try_from(target: AuthorizationFile) -> io::Result<Self> {
        if let Some(loaded) = Self::try_from(&target)? {
            return Ok(Some(loaded));
        }
        if target.0.extension().and_then(|ext| ext.to_str()) != Some("ron") {
            return Ok(None);
        }
        for legacy in [target.0.with_extension(""), target.0.with_extension("json")] {
            let Some(parsed) =
                Option::<Vec<u8>>::try_from(BoundedRegular(legacy.as_ref(), MAX_REMOTE_READ_BYTES))
                    .map_err(FileCodecError::Io)
                    .and_then(|opt| {
                        opt.map(|bytes| {
                            let bytes: &[u8] = &bytes;
                            ({ serde_json::from_slice::<StoredAuthorizations>(bytes) })
                                .map_err(FileCodecError::Decode)
                        })
                        .transpose()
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
            let fingerprint = AuthorizationWriteFn::from(&target)(&parsed)?;
            let mut backup = legacy.as_os_str().to_os_string();
            backup.push(".migrated");
            let _ = fs::rename(&legacy, Path::new(&backup));
            return Ok(Some((fingerprint, parsed)));
        }
        Ok(None)
    }
}

pub(crate) type AuthorizationWriteFn<'a> =
    Box<dyn FnOnce(&StoredAuthorizations) -> io::Result<u64> + 'a>;

impl<'a> From<&'a AuthorizationFile> for AuthorizationWriteFn<'a> {
    fn from(target: &'a AuthorizationFile) -> Self {
        Box::new(move |file| {
            let pretty = PrettyConfig::new()
                .struct_names(false)
                .separate_tuple_members(true);
            let text = format!(
                "{}\n",
                ser::to_string_pretty(file, pretty).map_err(io::Error::other)?
            );
            let _ = PrivateFileWritten::try_from((target.0.as_path(), text.as_bytes()))?;
            let mut hasher = DefaultHasher::new();
            hasher.write(text.as_bytes());
            Ok(hasher.finish())
        })
    }
}

pub(crate) struct Token(pub(crate) String);

impl Default for Token {
    fn default() -> Self {
        Self(format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ))
    }
}

impl PartialEq<str> for Token {
    fn eq(&self, other: &str) -> bool {
        if self.0.len() != other.len() {
            return false;
        }
        let mut difference = 0_u8;
        for (left, right) in self.0.bytes().zip(other.bytes()) {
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

impl Default for StoredAuthorizations {
    fn default() -> Self {
        Self {
            version: 1,
            pairing_token: Token::default().0,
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

impl From<&str> for TokenHash {
    fn from(token: &str) -> Self {
        let hash = digest(&SHA256, token.as_bytes());
        let mut encoded = String::with_capacity(hash.as_ref().len() * 2);
        for byte in hash.as_ref() {
            let _ = write!(encoded, "{byte:02x}");
        }
        Self(encoded)
    }
}

impl PartialEq<&str> for TokenHash {
    fn eq(&self, token: &&str) -> bool {
        let other = Self::from(*token);
        if self.0.len() != other.0.len() {
            return false;
        }
        let mut difference = 0_u8;
        for (left, right) in self.0.bytes().zip(other.0.bytes()) {
            difference |= left ^ right;
        }
        difference == 0
    }
}
