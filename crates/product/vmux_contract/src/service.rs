use bevy_ecs::prelude::{Component, Entity, Message};
use serde::{Deserialize, Serialize};
#[cfg(not(target_os = "ios"))]
use vmux_transport::service::{RemoteDriverHandle, RemoteOperationHandle, ServiceProtocolHandle};
use vmux_transport::{DeviceId, PairingDeepLink, PairingLink, PairingLinkError, PairingWebUrl};

#[cfg(not(target_os = "ios"))]
#[derive(Component, Clone)]
pub struct Operations(pub RemoteOperationHandle);

#[cfg(not(target_os = "ios"))]
#[derive(Component, Default)]
pub struct Protocols(pub Vec<ServiceProtocolHandle>);

#[cfg(not(target_os = "ios"))]
#[derive(Component, Default)]
pub struct Remote(pub Option<RemoteDriverHandle>);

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

impl TryFrom<&PairingLink> for PairingInfo {
    type Error = PairingLinkError;

    fn try_from(link: &PairingLink) -> Result<Self, Self::Error> {
        Ok(Self {
            url: PairingWebUrl::try_from(link)?.0,
            deep_link: PairingDeepLink::try_from((link, "vmux"))?.0,
        })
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
