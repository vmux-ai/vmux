use std::path::Path;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::Component;
use vmux_transport::DeviceId;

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

pub struct AccountRelayCredentialIo(std::path::PathBuf);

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
        let target = Self(path.to_path_buf());
        let body = format!("{}\n{}\n", device_id.as_str(), assertion);
        PrivateFile::new(target.0).write(body.as_bytes())
    }

    pub fn clear_current() {
        let paths = RemotePaths::current();
        let target = Self(paths.relay_assertion());
        let _ = std::fs::remove_file(target.0);
        let _ = std::fs::remove_file(paths.relay_token());
        let _ = std::fs::remove_file(paths.relay_device());
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::TestTempDir;

    use super::*;

    #[test]
    fn account_relay_credential_round_trips_and_rejects_anonymous_tokens() {
        let dir = TestTempDir::new("vmux-svc-cred").expect("tempdir");
        let path = dir.join("remote-relay-assertion");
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
