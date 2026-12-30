use std::env;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use super::credential::WaitedAccountRelayCredential;
use super::file::{PrivateFileWritten, RemoteFileText};
use crate::remote::pairing::{PairingInfo, PersistedRelay, PreparedPairing, Relay};
use crate::{RemoteAuthorizationStore, RemotePaths};

impl TryFrom<(&RemoteAuthorizationStore, Duration)> for PreparedPairing {
    type Error = io::Error;

    fn try_from(
        (authorizations, timeout): (&RemoteAuthorizationStore, Duration),
    ) -> io::Result<Self> {
        let _credential = WaitedAccountRelayCredential::try_from(timeout)?.0;
        let pairing_token = String::try_from(&crate::RemoteAuthorizationStoreIo(authorizations))?;
        let relay = Relay::from(RelayEnv::default().0.as_deref());
        let path = RemotePaths::current().relay_url();
        let persisted = PersistedRelay::from(&relay).to_string();
        let _ = PrivateFileWritten::try_from((path.as_path(), persisted.as_bytes()))?;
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
    pub xdg_config_home: Option<OsString>,
}

pub(crate) struct ProcessServiceEnv;

impl From<ProcessServiceEnv> for ServiceEnvConfig {
    fn from(_: ProcessServiceEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in env::vars_os() {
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

impl Default for RelayStorage {
    fn default() -> Self {
        let path = RemotePaths::current().relay_url();
        let persisted = RemoteFileText::try_from(path.as_path())
            .ok()
            .map(|text| text.0);
        let relay = Relay::from((RelayEnv::default().0.as_deref(), persisted.as_deref()));

        if let Some(recorded) = &persisted
            && !recorded.trim().is_empty()
            && PersistedRelay::try_from(recorded.as_str()).is_err()
        {
            tracing::warn!(
                recorded = %recorded.trim(),
                path = %path.display(),
                dialling = %relay.as_ref(),
                "remote relay: the recorded relay was not written for this transport, so the port it names is not one this build can dial"
            );
        }
        Self(relay)
    }
}

pub(crate) type RelayPairingFn<'a> =
    Box<dyn FnOnce(&str, &str) -> Result<Option<PairingInfo>, String> + 'a>;

impl<'a> From<&'a RelayStorage> for RelayPairingFn<'a> {
    fn from(storage: &'a RelayStorage) -> Self {
        Box::new(move |relay_token, pairing_token| {
            let paths = RemotePaths::current();
            let Some(device) =
                Option::<String>::from(RemoteRegistration(paths.relay_registration()))
            else {
                return Ok(None);
            };
            let Some(fingerprint) = Option::<String>::from(RemoteRegistration(paths.fingerprint()))
            else {
                return Ok(None);
            };
            let parsed = url::Url::parse(storage.0.as_ref()).map_err(|error| error.to_string())?;
            let host = parsed.host_str().ok_or("relay url has no host")?;
            let scheme = parsed.scheme();
            let base_url = match parsed.port() {
                Some(port) => format!("{scheme}://{host}:{port}"),
                None => format!("{scheme}://{host}"),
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
        })
    }
}

struct RemoteRegistration(PathBuf);

impl From<RemoteRegistration> for Option<String> {
    fn from(registration: RemoteRegistration) -> Self {
        let contents = RemoteFileText::try_from(registration.0.as_path()).ok()?.0;
        let trimmed = contents.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }
}
