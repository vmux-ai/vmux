use std::path::PathBuf;

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};
use url::Url;
use vmux_profile::RemoteAppPaths;
use vmux_transport::{ClientCredential, DeviceId, PairingLink, PairingLinkError};
use vmux_ui::i18n::translate;

use crate::driver::credentials::CredentialsFile;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CredentialsPath(pub(crate) Option<PathBuf>);

impl Default for CredentialsPath {
    fn default() -> Self {
        Self(Self::default_path())
    }
}

impl CredentialsPath {
    #[cfg(test)]
    pub(crate) fn at(path: PathBuf) -> Self {
        Self(Some(path))
    }

    pub(crate) fn load(&self) -> Result<Option<Credentials>, String> {
        let Some(path) = self.0.as_ref() else {
            return Ok(None);
        };
        let Some(raw) = CredentialsFile::read(path)? else {
            return Ok(None);
        };
        serde_json::from_str(&raw)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn save(&self, credentials: &Credentials) -> Result<(), String> {
        let path = self
            .0
            .as_ref()
            .ok_or_else(|| "credentials path unavailable".to_string())?;
        let body = serde_json::to_string(credentials).map_err(|error| error.to_string())?;
        CredentialsFile::write(path, body.as_bytes())
    }

    pub(crate) fn remove(&self) -> Result<(), String> {
        let Some(path) = self.0.as_ref() else {
            return Ok(());
        };
        CredentialsFile::remove(path)
    }

    fn default_path() -> Option<PathBuf> {
        RemoteAppPaths::current().map(|paths| paths.pairing_file())
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Credentials {
    pub(crate) base_url: String,
    #[serde(alias = "token")]
    pub(crate) relay_token: String,
    #[serde(default)]
    pub(crate) credential: Option<ClientCredential>,
    #[serde(default)]
    pub(crate) client_id: DeviceId,
    #[serde(default)]
    pub(crate) fingerprint: String,
    #[serde(default)]
    pub(crate) device: String,
}

impl Credentials {
    pub(crate) fn endpoint(&self) -> Option<crate::driver::quic::Endpoint> {
        if self.fingerprint.is_empty()
            || self.device.is_empty()
            || self.client_id.as_str().is_empty()
        {
            return None;
        }
        let credential = self.credential.clone()?;
        let parsed = Url::parse(&self.base_url).ok()?;
        let host = parsed.host_str()?;
        let port = parsed.port().unwrap_or(443);
        Some(crate::driver::quic::Endpoint {
            address: format!("{host}:{port}"),
            relay_token: self.relay_token.clone(),
            credential,
            client_id: self.client_id.clone(),
            fingerprint: self.fingerprint.clone(),
            desktop: DeviceId::new(&self.device),
        })
    }

    pub(crate) fn parse(input: &str) -> Result<Self, String> {
        let link = PairingLink::parse(input).map_err(Self::translate_error)?;
        Ok(Self {
            base_url: link.base_url,
            relay_token: link.relay_token,
            credential: Some(ClientCredential::Pairing(link.pairing_token)),
            client_id: DeviceId::new(uuid::Uuid::new_v4().simple().to_string()),
            fingerprint: link.fingerprint,
            device: link.device,
        })
    }

    pub(crate) fn pairing_url(&self) -> String {
        let Some(ClientCredential::Pairing(pairing_token)) = &self.credential else {
            return String::new();
        };
        PairingLink {
            base_url: self.base_url.clone(),
            relay_token: self.relay_token.clone(),
            pairing_token: pairing_token.clone(),
            fingerprint: self.fingerprint.clone(),
            device: self.device.clone(),
        }
        .to_web_url()
        .unwrap_or_default()
    }

    fn translate_error(error: PairingLinkError) -> String {
        match error {
            PairingLinkError::MissingUrl => translate("mobile-url-paste-full"),
            PairingLinkError::InvalidUrl => translate("mobile-url-invalid"),
            PairingLinkError::MissingAddress => translate("mobile-url-no-address"),
            PairingLinkError::InvalidAddress => translate("mobile-url-bad-address"),
            PairingLinkError::UnsupportedScheme => translate("mobile-url-scheme"),
            PairingLinkError::MissingToken => translate("mobile-url-no-token"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::remote::Api;

    #[test]
    fn a_pairing_link_carries_the_certificate_fingerprint() {
        let expected = "c620a502885ddf230420184cc3a1b190792c14c1049ab76a6a63596054a1025e";

        let pasted = Credentials::parse(&format!(
            "https://mac.example.ts.net/#token=secret&fp={expected}"
        ))
        .unwrap();
        let deep_link = Credentials::parse(&format!(
            "vmux://pair?base=https%3A%2F%2Fmac.example.ts.net&token=secret&fp={expected}"
        ))
        .unwrap();

        assert_eq!(pasted.fingerprint, expected);
        assert_eq!(deep_link.fingerprint, expected);
        assert_eq!(pasted.relay_token, "secret");
        assert_eq!(
            pasted.credential,
            Some(ClientCredential::Pairing("secret".to_string()))
        );
    }

    #[test]
    fn a_link_without_a_fingerprint_parses_but_cannot_be_dialled() {
        let credentials = Credentials::parse("https://mac.example.ts.net/#token=secret").unwrap();

        assert!(credentials.fingerprint.is_empty());
        assert_eq!(credentials.relay_token, "secret");
        assert!(
            Api::new(credentials).is_err(),
            "an unpinned pairing must be refused, not silently downgraded"
        );
    }

    #[test]
    fn a_written_pairing_preserves_transport_credentials() {
        let original = Credentials {
            base_url: "https://mac.example.ts.net".to_string(),
            relay_token: "relay-secret".to_string(),
            credential: Some(ClientCredential::Pairing("pairing-secret".to_string())),
            client_id: DeviceId::new("phone-a"),
            fingerprint: "c620a502885ddf230420184cc3a1b190".to_string(),
            device: "device-1".to_string(),
        };
        let parsed = Credentials::parse(&original.pairing_url()).unwrap();

        assert_eq!(parsed.base_url, original.base_url);
        assert_eq!(parsed.relay_token, original.relay_token);
        assert_eq!(parsed.credential, original.credential);
        assert_eq!(parsed.fingerprint, original.fingerprint);
        assert_eq!(parsed.device, original.device);
        assert!(!parsed.client_id.as_str().is_empty());
        assert_ne!(parsed.client_id, original.client_id);
    }

    #[test]
    fn parses_pairing_url() {
        let credentials =
            Credentials::parse("paste into Vmux: https://mac.example.ts.net/#token=secret")
                .unwrap();

        assert_eq!(credentials.base_url, "https://mac.example.ts.net");
        assert_eq!(credentials.relay_token, "secret");
        assert_eq!(
            credentials.credential,
            Some(ClientCredential::Pairing("secret".to_string()))
        );
        assert!(credentials.fingerprint.is_empty());
        assert!(credentials.device.is_empty());
        assert!(!credentials.client_id.as_str().is_empty());
    }

    #[test]
    fn parses_pairing_deep_link() {
        let credentials = Credentials::parse(
            "vmux://pair?base=https%3A%2F%2Fmac.example.ts.net%3A54821&token=secret",
        )
        .unwrap();

        assert_eq!(credentials.base_url, "https://mac.example.ts.net:54821");
        assert_eq!(credentials.relay_token, "secret");
        assert_eq!(
            credentials.credential,
            Some(ClientCredential::Pairing("secret".to_string()))
        );
        assert!(credentials.fingerprint.is_empty());
        assert!(credentials.device.is_empty());
    }

    #[test]
    fn pairing_url_preserves_relay_path() {
        let credentials =
            Credentials::parse("http://localhost:8787/r/device-1/#token=secret").unwrap();

        assert_eq!(credentials.base_url, "http://localhost:8787/r/device-1");
        assert_eq!(credentials.relay_token, "secret");
    }

    #[test]
    fn credential_write_and_remove_failures_are_observable() {
        let root = std::env::temp_dir().join(format!("vmux-mobile-cred-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let directory_target = root.join("as-dir");
        std::fs::create_dir_all(&directory_target).unwrap();
        let storage = CredentialsPath::at(directory_target);
        let credentials = Credentials {
            base_url: "https://mac.example.ts.net".to_string(),
            relay_token: "relay".to_string(),
            credential: Some(ClientCredential::Device("device-tok".to_string())),
            client_id: DeviceId::new("phone-1"),
            fingerprint: "abcd".to_string(),
            device: "mac-1".to_string(),
        };

        assert!(storage.save(&credentials).is_err());
        assert!(storage.remove().is_err());

        let _ = std::fs::remove_dir_all(&root);
    }
}
