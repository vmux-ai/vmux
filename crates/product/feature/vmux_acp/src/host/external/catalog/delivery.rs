use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::EntityTarget;
use vmux_ecs::service::{ServiceConnected, ServiceMessageSet, ServiceRequest};
use vmux_ecs::time::{Clock, Deadline};
use vmux_session::AgentId;
use vmux_session::provider::{
    Capability as CatalogCapability, Generation as CatalogGeneration, Origin as CatalogOrigin,
    Read as CatalogRead, Received as CatalogReceived, Source as CatalogSource,
};

use super::{
    AcpCatalogRead, AcpCatalogReceived, CATALOG_CONCURRENCY, CATALOG_REQUEST_TIMEOUT,
    CatalogBinding, CatalogPhase, CatalogQueued, CatalogStarted, CatalogTimeout, CatalogWitness,
    RetiringCatalog,
};
use crate::host::acp::installed::Checked;

pub(super) struct DeliveryPlugin;

impl bevy_app::prelude::Plugin for DeliveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (retire, send, receive.after(ServiceMessageSet))
                .chain()
                .in_set(CatalogPhase::Delivery),
        );
    }
}

fn retire(sources: Query<Entity, With<RetiringCatalog>>, mut commands: Commands) {
    for entity in &sources {
        commands.entity(entity).despawn();
    }
}

fn send(
    operations: Query<
        (
            Entity,
            &ChildOf,
            &CatalogRead,
            &vmux_ecs::OperationState,
            Option<&CatalogStarted>,
            Option<&CatalogQueued>,
            Option<(&CatalogBinding, &Checked)>,
        ),
        With<AcpCatalogRead>,
    >,
    sources: Query<&EntityTarget<CatalogRead>, (With<CatalogSource>, Without<RetiringCatalog>)>,
    witness: CatalogWitness,
    connected: Query<(), With<ServiceConnected>>,
    clock: Option<Res<Clock>>,
    mut requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    if connected.is_empty() {
        return;
    }
    let mut running = 0;
    let mut queued = Vec::new();
    for (entity, _, read, state, started, _, _) in &operations {
        if !matches!(
            state,
            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
        ) {
            continue;
        }
        if started.is_some() {
            running += 1;
        } else {
            queued.push((read.wire_id, entity));
        }
    }
    queued.sort_by_key(|(order, _)| *order);
    for (_, operation) in queued {
        if running >= CATALOG_CONCURRENCY {
            break;
        }
        let Ok((_, parent, _, _, _, wire, binding)) = operations.get(operation) else {
            continue;
        };
        let Some(wire) = wire else {
            break;
        };
        if binding.is_some_and(|(binding, source)| !witness.accepts(binding, source)) {
            continue;
        }
        if !sources
            .get(parent.parent())
            .is_ok_and(|target| vmux_ecs::EntityTargetOps(*target).entity() == operation)
        {
            continue;
        }
        let now = clock
            .as_deref()
            .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
        requests.write(ServiceRequest(wire.0.clone()));
        let mut target = commands.entity(operation);
        target
            .insert((vmux_ecs::OperationState::Running, CatalogStarted(now)))
            .remove::<CatalogQueued>();
        if let Some(clock) = clock.as_deref() {
            target.insert(Deadline::<CatalogTimeout>::after(
                clock,
                CATALOG_REQUEST_TIMEOUT,
            ));
        }
        commands
            .entity(parent.parent())
            .insert(CatalogCapability::Pending);
        running += 1;
    }
}

fn receive(
    mut received: MessageReader<AcpCatalogReceived>,
    operations: Query<
        (
            Entity,
            &ChildOf,
            &CatalogRead,
            &vmux_ecs::OperationState,
            Option<(&CatalogBinding, &Checked)>,
        ),
        (Without<CatalogQueued>, With<CatalogStarted>),
    >,
    sources: Query<
        (
            &AgentId,
            &CatalogGeneration,
            &EntityTarget<CatalogRead>,
            &CatalogOrigin,
        ),
        (With<CatalogSource>, Without<RetiringCatalog>),
    >,
    witness: CatalogWitness,
    mut canonical: MessageWriter<CatalogReceived>,
    mut commands: Commands,
) {
    for received in received.read() {
        let Some((operation, parent, read, status, binding)) = operations
            .iter()
            .find(|(_, _, read, _, _)| read.wire_id == received.request_id)
        else {
            continue;
        };
        if binding.is_some_and(|(binding, source)| !witness.accepts(binding, source)) {
            continue;
        }
        let Ok((agent, generation, target, origin)) = sources.get(parent.parent()) else {
            continue;
        };
        if *origin != CatalogOrigin::Acp
            || agent.0 != received.agent_id
            || generation.0 != read.generation
            || vmux_ecs::EntityTargetOps(*target).entity() != operation
            || *status != vmux_ecs::OperationState::Running
        {
            continue;
        }
        let result = match &received.error {
            Some(error) => Err(error.clone()),
            None => Ok(super::AcpCatalogReceivedOps(received).sessions()),
        };
        commands
            .entity(operation)
            .remove::<Deadline<CatalogTimeout>>();
        canonical.write(CatalogReceived {
            operation,
            supported: received.supported,
            result,
        });
    }
}
