use bevy_ecs::prelude::{Component, Entity, Message};
use serde::{Deserialize, Serialize};

use crate::device::DeviceId;
use crate::pairing::{PairingDeepLink, PairingLink, PairingLinkError, PairingWebUrl};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AuthorizedDevice {
    pub id: DeviceId,
    pub authorized_at_unix: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PairingInfo {
    pub url: String,
    pub deep_link: String,
}

impl PairingInfo {
    pub const DEFAULT_SCHEME: &'static str = "vmux";
}

impl TryFrom<(&PairingLink, &str)> for PairingInfo {
    type Error = PairingLinkError;

    fn try_from((link, scheme): (&PairingLink, &str)) -> Result<Self, Self::Error> {
        Ok(Self {
            url: PairingWebUrl::try_from(link)?.0,
            deep_link: PairingDeepLink::try_from((link, scheme))?.0,
        })
    }
}

impl TryFrom<&PairingLink> for PairingInfo {
    type Error = PairingLinkError;

    fn try_from(link: &PairingLink) -> Result<Self, Self::Error> {
        Self::try_from((link, Self::DEFAULT_SCHEME))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedRemotePairing {
    pub relay_url: String,
    pub pairing_token: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountRelayAssertion {
    pub device_id: DeviceId,
    pub assertion: String,
}

#[derive(Component, Clone, Debug, Default, Eq, PartialEq)]
pub struct RemoteHostBootstrap {
    pub persisted_enabled: Option<bool>,
    pub devices: Vec<AuthorizedDevice>,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct SyncAccountRelayCredential {
    pub target: Entity,
    pub credential: Option<AccountRelayAssertion>,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct RelayCredentialSynced {
    pub target: Entity,
    pub credential: Option<AccountRelayAssertion>,
    pub ok: bool,
}

#[derive(Message, Clone, Copy, Debug, Eq, PartialEq)]
pub struct SetRemoteExposure {
    pub target: Entity,
    pub generation: u64,
    pub enabled: Option<bool>,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct RemoteExposureSaved {
    pub target: Entity,
    pub generation: u64,
    pub enabled: Option<bool>,
    pub error: Option<String>,
}

#[derive(Message, Clone, Copy, Debug, Eq, PartialEq)]
pub struct PrepareRemotePairing {
    pub target: Entity,
    pub generation: u64,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct RemotePairingPrepared {
    pub target: Entity,
    pub generation: u64,
    pub result: Result<PreparedRemotePairing, String>,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct QueryRemotePairing {
    pub target: Entity,
    pub relay_url: Option<String>,
    pub relay_token: String,
    pub pairing_token: String,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct RemotePairingQueried {
    pub target: Entity,
    pub pairing_token: String,
    pub result: Result<Option<PairingInfo>, String>,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct RevokeRemoteDevice {
    pub target: Entity,
    pub client_id: DeviceId,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct RemoteDeviceRevoked {
    pub target: Entity,
    pub client_id: DeviceId,
    pub result: Result<bool, String>,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct PollRemoteAuthorizations {
    pub target: Entity,
    pub relay_token: Option<String>,
    pub current_pairing_token: Option<String>,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct RemoteAuthorizationsPolled {
    pub target: Entity,
    pub devices: Vec<AuthorizedDevice>,
    pub pairing_token: String,
    pub updated_pairing: Option<PairingInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_info_supports_custom_and_default_schemes() {
        let link = PairingLink {
            base_url: "https://relay.example.com".to_string(),
            relay_token: "relay-tok".to_string(),
            pairing_token: "pair-tok".to_string(),
            fingerprint: "fp123".to_string(),
            device: "dev-1".to_string(),
        };

        let custom = PairingInfo::try_from((&link, "acme")).expect("custom scheme");
        assert!(custom.deep_link.starts_with("acme://pair?"));
        assert_eq!(custom.url, PairingWebUrl::try_from(&link).unwrap().0);

        let default = PairingInfo::try_from(&link).expect("default scheme");
        assert!(
            default
                .deep_link
                .starts_with(&format!("{}://pair?", PairingInfo::DEFAULT_SCHEME))
        );
    }
}
