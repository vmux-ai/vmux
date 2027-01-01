use std::path::PathBuf;

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};
use url::Url;
use vmux_profile::RemoteAppPaths;
use vmux_transport::{ClientCredential, DeviceId, PairingLink, PairingLinkError};
use vmux_ui::i18n::translate;

use crate::client::io::Endpoint;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CredentialsPath(pub(crate) Option<PathBuf>);

impl Default for CredentialsPath {
    fn default() -> Self {
        Self(
            RemoteAppPaths::try_from(())
                .ok()
                .map(|paths| paths.root.join("pairing.ron")),
        )
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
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

impl From<&Credentials> for Option<Endpoint> {
    fn from(credentials: &Credentials) -> Self {
        if credentials.fingerprint.is_empty()
            || credentials.device.is_empty()
            || credentials.client_id.as_ref().is_empty()
        {
            return None;
        }
        let credential = credentials.credential.clone()?;
        let parsed = Url::parse(&credentials.base_url).ok()?;
        let host = parsed.host_str()?;
        let port = parsed.port().unwrap_or(443);
        Some(Endpoint {
            address: format!("{host}:{port}"),
            relay_token: credentials.relay_token.clone(),
            credential,
            client_id: credentials.client_id.clone(),
            fingerprint: credentials.fingerprint.clone(),
            desktop: DeviceId::from(credentials.device.as_str()),
        })
    }
}

impl TryFrom<&str> for Credentials {
    type Error = String;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let link = input.parse::<PairingLink>().map_err(|error| match error {
            PairingLinkError::MissingUrl => translate("mobile-url-paste-full"),
            PairingLinkError::InvalidUrl => translate("mobile-url-invalid"),
            PairingLinkError::MissingAddress => translate("mobile-url-no-address"),
            PairingLinkError::InvalidAddress => translate("mobile-url-bad-address"),
            PairingLinkError::UnsupportedScheme => translate("mobile-url-scheme"),
            PairingLinkError::MissingToken => translate("mobile-url-no-token"),
        })?;
        Ok(Self {
            base_url: link.base_url,
            relay_token: link.relay_token,
            credential: Some(ClientCredential::Pairing(link.pairing_token)),
            client_id: DeviceId::from(uuid::Uuid::new_v4().simple().to_string()),
            fingerprint: link.fingerprint,
            device: link.device,
        })
    }
}

impl From<&Credentials> for String {
    fn from(credentials: &Credentials) -> Self {
        let Some(ClientCredential::Pairing(pairing_token)) = &credentials.credential else {
            return Self::new();
        };
        let link = PairingLink {
            base_url: credentials.base_url.clone(),
            relay_token: credentials.relay_token.clone(),
            pairing_token: pairing_token.clone(),
            fingerprint: credentials.fingerprint.clone(),
            device: credentials.device.clone(),
        };
        vmux_transport::PairingWebUrl::try_from(&link)
            .map(|url| url.0)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::io::QuicSession;

    #[test]
    fn a_pairing_link_carries_the_certificate_fingerprint() {
        let expected = "c620a502885ddf230420184cc3a1b190792c14c1049ab76a6a63596054a1025e";

        let pasted = Credentials::try_from(
            format!("https://mac.example.ts.net/#token=secret&fp={expected}").as_str(),
        )
        .unwrap();
        let deep_link = Credentials::try_from(
            format!("vmux://pair?base=https%3A%2F%2Fmac.example.ts.net&token=secret&fp={expected}")
                .as_str(),
        )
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
        let credentials =
            Credentials::try_from("https://mac.example.ts.net/#token=secret").unwrap();

        assert!(credentials.fingerprint.is_empty());
        assert_eq!(credentials.relay_token, "secret");
        assert!(
            QuicSession::try_from(credentials).is_err(),
            "an unpinned pairing must be refused, not silently downgraded"
        );
    }

    #[test]
    fn a_written_pairing_preserves_transport_credentials() {
        let original = Credentials {
            base_url: "https://mac.example.ts.net".to_string(),
            relay_token: "relay-secret".to_string(),
            credential: Some(ClientCredential::Pairing("pairing-secret".to_string())),
            client_id: DeviceId::from("phone-a"),
            fingerprint: "c620a502885ddf230420184cc3a1b190".to_string(),
            device: "device-1".to_string(),
        };
        let parsed = Credentials::try_from(String::from(&original).as_str()).unwrap();

        assert_eq!(parsed.base_url, original.base_url);
        assert_eq!(parsed.relay_token, original.relay_token);
        assert_eq!(parsed.credential, original.credential);
        assert_eq!(parsed.fingerprint, original.fingerprint);
        assert_eq!(parsed.device, original.device);
        assert!(!parsed.client_id.as_ref().is_empty());
        assert_ne!(parsed.client_id, original.client_id);
    }

    #[test]
    fn parses_pairing_url() {
        let credentials =
            Credentials::try_from("paste into Vmux: https://mac.example.ts.net/#token=secret")
                .unwrap();

        assert_eq!(credentials.base_url, "https://mac.example.ts.net");
        assert_eq!(credentials.relay_token, "secret");
        assert_eq!(
            credentials.credential,
            Some(ClientCredential::Pairing("secret".to_string()))
        );
        assert!(credentials.fingerprint.is_empty());
        assert!(credentials.device.is_empty());
        assert!(!credentials.client_id.as_ref().is_empty());
    }

    #[test]
    fn parses_pairing_deep_link() {
        let credentials = Credentials::try_from(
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
            Credentials::try_from("http://localhost:8787/r/device-1/#token=secret").unwrap();

        assert_eq!(credentials.base_url, "http://localhost:8787/r/device-1");
        assert_eq!(credentials.relay_token, "secret");
    }
}
