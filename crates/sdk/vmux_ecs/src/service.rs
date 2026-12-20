#![cfg(host)]

#[cfg(feature = "product")]
use std::sync::Arc;

#[cfg(feature = "product")]
use bevy_app::{App, Update};
use bevy_ecs::prelude::{Component, Resource};
#[cfg(feature = "product")]
use bevy_ecs::prelude::{IntoScheduleConfigs, Message, MessageReader, MessageWriter};
use tokio::sync::mpsc;
#[cfg(feature = "product")]
use vmux_api::protocol::{ClientMessage, ServiceMessage};
#[cfg(feature = "product")]
pub use vmux_api::service::ServiceMessageSet;
#[cfg(feature = "product")]
use vmux_api::service::ServiceMessageVariant;
#[cfg(feature = "product")]
use vmux_transport::service::{RemoteDriver, RemoteOperationStore, ServiceProtocolDriver};

pub use crate::shutdown::{Shutdown, ShutdownComplete, ShutdownPending};

#[crate::system_set]
pub struct ShutdownSet;

#[derive(Resource)]
pub struct Restarting;

#[derive(Component, Clone)]
pub struct Executor(pub tokio::runtime::Handle);

#[derive(Component, Clone)]
pub struct Wake(pub mpsc::UnboundedSender<()>);

#[cfg(feature = "product")]
#[derive(Component, Clone)]
#[allow(unknown_lints, vmux_ecs_ownership)]
pub struct Operations(pub Arc<dyn RemoteOperationStore>);

#[cfg(feature = "product")]
#[derive(Component, Default)]
#[allow(unknown_lints, vmux_ecs_ownership)]
pub struct Protocols(pub Vec<Arc<dyn ServiceProtocolDriver>>);

#[cfg(feature = "product")]
#[derive(Component, Default)]
#[allow(unknown_lints, vmux_ecs_ownership)]
pub struct Remote(pub Option<Arc<dyn RemoteDriver>>);

#[crate::system_set]
pub struct Register;

#[cfg(feature = "product")]
#[derive(Clone, Message)]
pub struct ServiceRequest(pub ClientMessage);

#[cfg(feature = "product")]
#[derive(Clone, Message)]
pub struct ServiceInbound(pub ServiceMessage);

#[cfg(feature = "product")]
pub trait ServiceMessageAppExt {
    fn add_service_message<M>(&mut self) -> &mut Self
    where
        M: ServiceMessageVariant;
}

#[cfg(feature = "product")]
impl ServiceMessageAppExt for App {
    fn add_service_message<M>(&mut self) -> &mut Self
    where
        M: ServiceMessageVariant,
    {
        self.add_message::<ServiceInbound>()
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
            .add_systems(Update, route_message::<M>.in_set(ServiceMessageDecodeSet))
    }
}

#[cfg(feature = "product")]
#[crate::system_set]
pub struct ServiceMessageIngressSet;

#[cfg(feature = "product")]
#[crate::system_set]
struct ServiceMessageDecodeSet;

#[cfg(feature = "product")]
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
pub struct ServiceConnected;

#[derive(Component)]
pub struct ServicePersistent;

#[derive(Resource, Default)]
pub struct ServiceDetaching;

#[derive(Component, Clone, Debug)]
pub struct ServiceUnavailable(pub String);
