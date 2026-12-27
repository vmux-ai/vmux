use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Component, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Resource, SystemSet,
};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use vmux_api::protocol::{ClientMessage, ServiceMessage};
pub use vmux_api::service::ServiceMessageSet;
use vmux_api::service::ServiceMessageVariant;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShutdownSet;

#[derive(Resource)]
pub struct Restarting;

#[derive(Component, Clone)]
pub struct Executor(pub Handle);

#[derive(Component, Clone)]
pub struct Wake(pub mpsc::UnboundedSender<()>);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Register;

#[derive(Clone, Message)]
pub struct ServiceRequest(pub ClientMessage);

#[derive(Clone, Message)]
pub struct ServiceInbound(pub ServiceMessage);

#[derive(Resource)]
struct ServiceMessageInstalled<M>(PhantomData<fn() -> M>);

pub struct ServiceMessagePlugin<M>(PhantomData<fn() -> M>);

impl<M> Default for ServiceMessagePlugin<M> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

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

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ServiceMessageIngressSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

#[cfg(test)]
mod tests {
    use bevy_ecs::component::StorageType;
    use bevy_ecs::prelude::World;

    use super::ServiceConnected;

    #[test]
    fn service_connected_uses_sparse_set_storage() {
        let mut world = World::new();
        let id = world.register_component::<ServiceConnected>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet,
        );
    }
}
