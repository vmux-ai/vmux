use std::time::{Duration, Instant};

use super::file::{PrivateFile, RemoteFs};
use crate::remote::pairing::{PairingInfo, PersistedRelay, PreparedPairing, Relay};
use crate::{AccountRelayCredential, RemoteAuthorizationStore, RemotePaths};

impl PreparedPairing {
    pub fn prepare(
        authorizations: &RemoteAuthorizationStore,
        timeout: Duration,
    ) -> std::io::Result<Self> {
        let _credential = AccountRelayCredential::wait(timeout)?;
        let pairing_token = crate::RemoteAuthorizationStoreIo(authorizations).pairing_token()?;
        let relay = RelayStorage::from_env();
        RelayStorage(relay.clone()).persist()?;
        Ok(Self {
            relay,
            pairing_token,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceEnvConfig {
    pub remote_relay_url: Option<String>,
    pub shell: Option<String>,
    pub xdg_config_home: Option<std::ffi::OsString>,
}

pub(crate) struct ProcessServiceEnv;

impl From<ProcessServiceEnv> for ServiceEnvConfig {
    fn from(_: ProcessServiceEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in std::env::vars_os() {
            if key == "VMUX_REMOTE_RELAY_URL" {
                if let Ok(raw) = value.into_string() {
                    config.remote_relay_url = Some(raw);
                }
            } else if key == "SHELL" {
                if let Ok(raw) = value.into_string() {
                    let trimmed = raw.trim();
                    if !trimmed.is_empty() {
                        config.shell = Some(trimmed.to_string());
                    }
                }
            } else if key == "XDG_CONFIG_HOME" {
                config.xdg_config_home = Some(value);
            }
        }
        config
    }
}

struct RelayEnv(Option<String>);

impl Default for RelayEnv {
    fn default() -> Self {
        Self(ServiceEnvConfig::from(ProcessServiceEnv).remote_relay_url)
    }
}

pub(crate) struct RelayStorage(pub(crate) Relay);

impl RelayStorage {
    pub(crate) fn from_env() -> Relay {
        Relay::resolve(RelayEnv::default().0.as_deref())
    }

    pub(crate) fn configured() -> Relay {
        let path = RemotePaths::current().relay_url();
        let persisted = RemoteFs::read_to_string(&path).ok();
        let relay = Relay::configured_from(RelayEnv::default().0.as_deref(), persisted.as_deref());

        if let Some(recorded) = &persisted
            && !recorded.trim().is_empty()
            && PersistedRelay::parse(recorded).is_none()
        {
            tracing::warn!(
                recorded = %recorded.trim(),
                path = %path.display(),
                dialling = %relay.url(),
                "remote relay: the recorded relay was not written for this transport, so the port it names is not one this build can dial"
            );
        }
        relay
    }

    pub(crate) fn persist(&self) -> std::io::Result<()> {
        let path = RemotePaths::current().relay_url();
        PrivateFile::new(path).write(PersistedRelay::from(&self.0).contents())
    }

    pub(crate) fn base_url(&self) -> Result<Option<String>, String> {
        if RemoteRegistration::current().device().is_none() {
            return Ok(None);
        }
        let parsed = url::Url::parse(self.0.url()).map_err(|error| error.to_string())?;
        let host = parsed.host_str().ok_or("relay url has no host")?;
        let scheme = parsed.scheme();
        match parsed.port() {
            Some(port) => Ok(Some(format!("{scheme}://{host}:{port}"))),
            None => Ok(Some(format!("{scheme}://{host}"))),
        }
    }

    pub(crate) fn pairing(
        &self,
        relay_token: &str,
        pairing_token: &str,
    ) -> Result<Option<PairingInfo>, String> {
        let registration = RemoteRegistration::current();
        let (Some(base_url), Some(device), Some(fingerprint)) = (
            self.base_url()?,
            registration.device(),
            registration.fingerprint(),
        ) else {
            return Ok(None);
        };
        PairingInfo::try_from(&vmux_transport::PairingLink {
            base_url,
            relay_token: relay_token.to_string(),
            pairing_token: pairing_token.to_string(),
            fingerprint,
            device,
        })
        .map(Some)
        .map_err(|error| error.to_string())
    }

    pub(crate) fn wait_for_pairing(
        &self,
        relay_token: &str,
        pairing_token: &str,
        timeout: Duration,
    ) -> std::io::Result<String> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(pairing) = self
                .pairing(relay_token, pairing_token)
                .map_err(std::io::Error::other)?
            {
                return Ok(pairing.url);
            }
            if Instant::now() >= deadline {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("{} has not registered this desktop yet", self.0.url()),
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

struct RemoteRegistration(RemotePaths);

impl RemoteRegistration {
    fn current() -> Self {
        Self(RemotePaths::current())
    }

    fn device(&self) -> Option<String> {
        Self::read(&self.0.relay_registration())
    }

    fn fingerprint(&self) -> Option<String> {
        Self::read(&self.0.fingerprint())
    }

    fn read(path: &std::path::Path) -> Option<String> {
        let contents = RemoteFs::read_to_string(path).ok()?;
        let trimmed = contents.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }
}
