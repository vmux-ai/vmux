#![cfg(host)]

use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Component, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Resource,
};
use tokio::sync::mpsc;
use vmux_api::protocol::{ClientMessage, ServiceMessage};
pub use vmux_api::service::ServiceMessageSet;
use vmux_api::service::ServiceMessageVariant;
use vmux_transport::service::{RemoteDriverHandle, RemoteOperationHandle, ServiceProtocolHandle};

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
