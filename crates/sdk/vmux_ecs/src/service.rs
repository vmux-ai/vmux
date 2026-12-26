#![cfg(host)]

use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Component, Entity, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Resource,
};
use tokio::sync::mpsc;
use vmux_api::protocol::{ClientMessage, ServiceMessage};
pub use vmux_api::service::ServiceMessageSet;
use vmux_api::service::ServiceMessageVariant;
pub use vmux_transport::DeviceId;
use vmux_transport::service::{RemoteDriverHandle, RemoteOperationHandle, ServiceProtocolHandle};
use vmux_transport::{PairingDeepLink, PairingLink, PairingLinkError, PairingWebUrl};

pub use crate::shutdown::{Shutdown, ShutdownComplete, ShutdownPending};

#[crate::system_set]
pub struct ShutdownSet;

#[derive(Resource)]
pub struct Restarting;

#[derive(Component, Clone)]
pub struct Executor(pub tokio::runtime::Handle);

#[derive(Component, Clone)]
pub struct Wake(pub mpsc::UnboundedSender<()>);

#[derive(Component, Clone)]
pub struct Operations(pub RemoteOperationHandle);

#[derive(Component, Default)]
pub struct Protocols(pub Vec<ServiceProtocolHandle>);

#[derive(Component, Default)]
pub struct Remote(pub Option<RemoteDriverHandle>);

#[crate::system_set]
pub struct Register;

#[derive(Clone, Message)]
pub struct ServiceRequest(pub ClientMessage);

#[derive(Clone, Message)]
pub struct ServiceInbound(pub ServiceMessage);

#[derive(Resource)]
struct ServiceMessageInstalled<M>(PhantomData<fn() -> M>);

#[crate::phantom_default]
pub struct ServiceMessagePlugin<M>(PhantomData<fn() -> M>);

impl<M: ServiceMessageVariant> Plugin for ServiceMessagePlugin<M> {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if !app
            .world()
            .contains_resource::<ServiceMessageInstalled<M>>()
        {
            app.insert_resource(ServiceMessageInstalled::<M>(PhantomData))
                .add_message::<ServiceInbound>()
                .add_message::<M>()
                .configure_sets(
                    Update,
                    (
                        ServiceMessageIngressSet,
                        ServiceMessageDecodeSet,
                        ServiceMessageSet,
                    )
                        .chain(),
                )
                .add_systems(Update, route_message::<M>.in_set(ServiceMessageDecodeSet));
        }
    }
}

#[crate::system_set]
pub struct ServiceMessageIngressSet;

#[crate::system_set]
struct ServiceMessageDecodeSet;

fn route_message<M: ServiceMessageVariant>(
    mut inbound: MessageReader<ServiceInbound>,
    mut messages: MessageWriter<M>,
) {
    for inbound in inbound.read() {
        let Some(message) = M::from_service_message(&inbound.0) else {
            continue;
        };
        messages.write(message);
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct ServiceConnected;

#[derive(Component)]
pub struct ServicePersistent;

#[derive(Resource, Default)]
pub struct ServiceDetaching;

#[derive(Component, Clone, Debug)]
pub struct ServiceUnavailable(pub String);

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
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
            deep_link: PairingDeepLink::try_from(link)?.0,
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
pub struct SyncAccountRelayCredentialResult {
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
