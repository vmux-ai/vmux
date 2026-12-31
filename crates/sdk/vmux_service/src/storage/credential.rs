use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::Component;
use vmux_profile::Product;
use vmux_transport::DeviceId;

use super::file::{PrivateFileWritten, RemoteFileRemoved, RemoteFileText};
use crate::RemotePaths;

#[derive(Clone, Debug, Eq, PartialEq, Component)]
pub struct AccountRelayCredential {
    pub device_id: DeviceId,
    pub assertion: String,
}

impl TryFrom<(DeviceId, String)> for AccountRelayCredential {
    type Error = ();

    fn try_from((device_id, assertion): (DeviceId, String)) -> Result<Self, ()> {
        let valid_device = uuid::Uuid::parse_str(device_id.as_ref()).is_ok_and(|id| !id.is_nil());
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
            return Err(());
        }
        Ok(Self {
            device_id,
            assertion,
        })
    }
}

impl FromStr for AccountRelayCredential {
    type Err = ();

    fn from_str(raw: &str) -> Result<Self, ()> {
        let mut lines = raw.lines().map(str::trim).filter(|line| !line.is_empty());
        let device_id = lines.next().ok_or(())?;
        let assertion = lines.next().ok_or(())?;
        if lines.next().is_some() {
            return Err(());
        }
        Self::try_from((DeviceId::from(device_id), assertion.to_string()))
    }
}

impl TryFrom<&Path> for AccountRelayCredential {
    type Error = ();

    fn try_from(path: &Path) -> Result<Self, ()> {
        let contents = RemoteFileText::try_from(path).map_err(|_| ())?.0;
        contents.parse()
    }
}

pub(crate) struct CurrentAccountRelayCredential(pub(crate) Option<AccountRelayCredential>);

impl From<()> for CurrentAccountRelayCredential {
    fn from((): ()) -> Self {
        let path = RemotePaths::default().relay_assertion;
        Self(AccountRelayCredential::try_from(path.as_path()).ok())
    }
}

pub(crate) struct WaitedAccountRelayCredential(pub(crate) AccountRelayCredential);

impl TryFrom<Duration> for WaitedAccountRelayCredential {
    type Error = io::Error;

    fn try_from(timeout: Duration) -> io::Result<Self> {
        let path = RemotePaths::default().relay_assertion;
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(credential) = AccountRelayCredential::try_from(path.as_path()) {
                return Ok(Self(credential));
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "Sign in to your {} account in the desktop app before enabling Live",
                        Product::NAME
                    ),
                ));
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

pub struct AccountRelayCredentialIo(pub PathBuf);

pub(crate) struct AccountRelayCredentialWritten;

impl TryFrom<(&Path, &DeviceId, &str)> for AccountRelayCredentialWritten {
    type Error = io::Error;

    fn try_from((path, device_id, assertion): (&Path, &DeviceId, &str)) -> io::Result<Self> {
        if AccountRelayCredential::try_from((device_id.clone(), assertion.to_string())).is_err() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid account relay assertion",
            ));
        }
        let body = format!("{}\n{}\n", device_id.as_ref(), assertion);
        let _ = PrivateFileWritten::try_from((path, body.as_bytes()))?;
        Ok(Self)
    }
}

pub(crate) struct CurrentAccountRelayCredentialWritten;

impl TryFrom<(&DeviceId, &str)> for CurrentAccountRelayCredentialWritten {
    type Error = io::Error;

    fn try_from((device_id, assertion): (&DeviceId, &str)) -> io::Result<Self> {
        let paths = RemotePaths::default();
        let _ = AccountRelayCredentialWritten::try_from((
            paths.relay_assertion.as_path(),
            device_id,
            assertion,
        ))?;
        let _ = RemoteFileRemoved::try_from(paths.relay_token.as_path());
        let _ = RemoteFileRemoved::try_from(paths.relay_device.as_path());
        Ok(Self)
    }
}

pub(crate) struct CurrentAccountRelayCredentialCleared;

impl From<()> for CurrentAccountRelayCredentialCleared {
    fn from((): ()) -> Self {
        let paths = RemotePaths::default();
        let _ = fs::remove_file(paths.relay_assertion);
        let _ = fs::remove_file(paths.relay_token);
        let _ = fs::remove_file(paths.relay_device);
        Self
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::TempDir;

    use super::*;

    #[test]
    fn account_relay_credential_round_trips_and_rejects_anonymous_tokens() {
        let dir = TempDir::new("vmux-svc-cred").expect("tempdir");
        let path = dir.join("remote-relay-assertion");
        let device = DeviceId::from(uuid::Uuid::new_v4().to_string());
        let assertion = "a1.deadbeef.cafebabe";

        AccountRelayCredentialWritten::try_from((path.as_path(), &device, assertion))
            .expect("write");
        let loaded = AccountRelayCredential::try_from(path.as_path()).expect("read");
        assert_eq!(&loaded.device_id, &device);
        assert_eq!(loaded.assertion, assertion);

        assert!(
            format!("{}\nanonymous-token", device.as_ref())
                .parse::<AccountRelayCredential>()
                .is_err()
        );
        assert!(
            "not-a-uuid\na1.deadbeef.cafebabe"
                .parse::<AccountRelayCredential>()
                .is_err()
        );
        assert!(
            AccountRelayCredentialWritten::try_from((path.as_path(), &device, "anonymous-token"))
                .is_err()
        );
    }
}
