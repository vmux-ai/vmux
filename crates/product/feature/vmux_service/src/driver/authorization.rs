use std::fmt::Write;
use std::hash::{DefaultHasher, Hasher};
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_ecs::prelude::Component;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use vmux_ecs::channel::SpawnSender;
use vmux_transport::{ClientCredential, DeviceId};

use super::file::{PrivateFile, RemoteFs};
use crate::RemotePaths;

#[derive(Clone, Debug, Eq, PartialEq, Component)]
pub struct AccountRelayCredential {
    pub device_id: DeviceId,
    pub assertion: String,
}

impl AccountRelayCredential {
    pub fn new(device_id: DeviceId, assertion: String) -> Option<Self> {
        let valid_device = uuid::Uuid::parse_str(device_id.as_str()).is_ok_and(|id| !id.is_nil());
        let valid_assertion = assertion
            .strip_prefix("a1.")
            .and_then(|rest| rest.split_once('.'))
            .is_some_and(|(claims, signature)| {
                !claims.is_empty()
                    && !signature.is_empty()
                    && !signature.contains('.')
                    && claims.bytes().all(|byte| byte.is_ascii_hexdigit())
                    && signature.bytes().all(|byte| byte.is_ascii_hexdigit())
            });
        if !valid_device || !valid_assertion {
            return None;
        }
        Some(Self {
            device_id,
            assertion,
        })
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let mut lines = raw.lines().map(str::trim).filter(|line| !line.is_empty());
        let device_id = lines.next()?;
        let assertion = lines.next()?;
        if lines.next().is_some() {
            return None;
        }
        Self::new(DeviceId::new(device_id), assertion.to_string())
    }

    pub fn read_current() -> Option<Self> {
        Self::read_at(&RemotePaths::current().relay_assertion())
    }

    pub fn read_at(path: &Path) -> Option<Self> {
        let contents = RemoteFs::read_to_string(path).ok()?;
        Self::parse(&contents)
    }

    pub fn wait(timeout: Duration) -> std::io::Result<Self> {
        let path = RemotePaths::current().relay_assertion();
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(credential) = Self::read_at(&path) {
                return Ok(credential);
            }
            if Instant::now() >= deadline {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "Sign in to your Vmux account in the desktop app before enabling Live",
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

pub struct AccountRelayCredentialIo;

impl AccountRelayCredentialIo {
    pub fn write_current(device_id: &DeviceId, assertion: &str) -> std::io::Result<()> {
        let paths = RemotePaths::current();
        Self::write_at(&paths.relay_assertion(), device_id, assertion)?;
        let _ = RemoteFs::remove_file(&paths.relay_token());
        let _ = RemoteFs::remove_file(&paths.relay_device());
        Ok(())
    }

    pub fn write_at(path: &Path, device_id: &DeviceId, assertion: &str) -> std::io::Result<()> {
        if AccountRelayCredential::new(device_id.clone(), assertion.to_string()).is_none() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid account relay assertion",
            ));
        }
        let body = format!("{}\n{}\n", device_id.as_str(), assertion);
        PrivateFile::new(path).write(body.as_bytes())
    }

    pub fn clear_current() {
        let paths = RemotePaths::current();
        let _ = std::fs::remove_file(paths.relay_assertion());
        let _ = std::fs::remove_file(paths.relay_token());
        let _ = std::fs::remove_file(paths.relay_device());
    }
}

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
            ClientCredential::Device(device_token) => {
                vmux_ecs::channel::SpawnSenderOps(&self.0.authenticate_device)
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
                    })?
            }
            ClientCredential::Pairing(pairing_token) => {
                vmux_ecs::channel::SpawnSenderOps(&self.0.pair_device)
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
                    })?
            }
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
        vmux_ecs::channel::SpawnSenderOps(&self.0.revalidate)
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
        vmux_ecs::channel::SpawnSenderOps(&self.0.revoke)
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
        vmux_ecs::channel::SpawnSenderOps(&self.0.reset)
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
        match AuthorizationFile::read(&self.0.path)? {
            Some((_, file)) => Ok(file),
            None => {
                let file = StoredAuthorizations::new();
                AuthorizationFile::write(&self.0.path, &file)?;
                Ok(file)
            }
        }
    }
}

pub(crate) struct AuthorizationFile;

impl AuthorizationFile {
    pub(crate) fn with_lock<T>(
        path: &Path,
        operation: impl FnOnce() -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        #[cfg(unix)]
        {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let parent = path.parent().unwrap_or_else(|| Path::new("."));
            let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("auth");
            let lock_path = parent.join(format!(".{name}.lock"));
            let lock_file = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(&lock_path)?;
            if !lock_file.metadata()?.file_type().is_file() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "authorization lock path must be a regular file",
                ));
            }
            loop {
                if unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX) } == 0 {
                    break;
                }
                let error = std::io::Error::last_os_error();
                if error.kind() != std::io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
            let result = operation();
            unsafe {
                libc::flock(lock_file.as_raw_fd(), libc::LOCK_UN);
            }
            result
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            operation()
        }
    }
    pub(crate) fn read(path: &Path) -> std::io::Result<Option<(u64, StoredAuthorizations)>> {
        match RemoteFs::read_bounded(path, RemoteFs::MAX_READ_BYTES, false) {
            Ok(bytes) => {
                let text = std::str::from_utf8(&bytes).map_err(|e| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("invalid remote authorization store: {e}"),
                    )
                })?;
                let parsed = ron::from_str(text).map_err(|e| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("invalid remote authorization store: {e}"),
                    )
                })?;
                Ok(Some((Self::fingerprint(&bytes), parsed)))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Self::migrate_legacy_json(path)
            }
            Err(error) => Err(error),
        }
    }

    fn migrate_legacy_json(path: &Path) -> std::io::Result<Option<(u64, StoredAuthorizations)>> {
        if path.extension().and_then(|ext| ext.to_str()) != Some("ron") {
            return Ok(None);
        }
        for legacy in [path.with_extension(""), path.with_extension("json")] {
            let Ok(bytes) = RemoteFs::read_bounded(&legacy, RemoteFs::MAX_READ_BYTES, false) else {
                continue;
            };
            let Ok(parsed) = serde_json::from_slice::<StoredAuthorizations>(&bytes) else {
                tracing::warn!(
                    "unreadable legacy authorization store {}; leaving untouched",
                    legacy.display()
                );
                return Ok(None);
            };
            let fingerprint = Self::write(path, &parsed)?;
            let mut backup = legacy.as_os_str().to_os_string();
            backup.push(".migrated");
            let _ = std::fs::rename(&legacy, Path::new(&backup));
            return Ok(Some((fingerprint, parsed)));
        }
        Ok(None)
    }

    pub(crate) fn write(path: &Path, file: &StoredAuthorizations) -> std::io::Result<u64> {
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let text = format!(
            "{}\n",
            ron::ser::to_string_pretty(file, pretty).map_err(std::io::Error::other)?
        );
        PrivateFile::new(path.to_path_buf()).write(text.as_bytes())?;
        Ok(Self::fingerprint(text.as_bytes()))
    }

    pub(crate) fn remove(path: &Path) -> std::io::Result<()> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn fingerprint(bytes: &[u8]) -> u64 {
        let mut hasher = DefaultHasher::new();
        hasher.write(bytes);
        hasher.finish()
    }
}

pub(crate) struct Token;

impl Token {
    pub(crate) fn generate() -> String {
        format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_relay_credential_round_trips_and_rejects_anonymous_tokens() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("remote-relay-assertion");
        let device = DeviceId::new(uuid::Uuid::new_v4().to_string());
        let assertion = "a1.deadbeef.cafebabe";

        AccountRelayCredentialIo::write_at(&path, &device, assertion).expect("write");
        let loaded = AccountRelayCredential::read_at(&path).expect("read");
        assert_eq!(&loaded.device_id, &device);
        assert_eq!(loaded.assertion, assertion);

        assert!(
            AccountRelayCredential::parse(&format!("{}\nanonymous-token", device.as_str()))
                .is_none()
        );
        assert!(AccountRelayCredential::parse("not-a-uuid\na1.deadbeef.cafebabe").is_none());
        assert!(AccountRelayCredentialIo::write_at(&path, &device, "anonymous-token").is_err());
    }
}
