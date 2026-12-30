use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::session::AgentId;
use vmux_contract::session::provider::{
    Capability as CatalogCapability, Generation as CatalogGeneration, Origin as CatalogOrigin,
    Read as CatalogRead, Received as CatalogReceived, Source as CatalogSource,
};
use vmux_ecs::EntityTarget;
use vmux_ecs::time::{Clock, Deadline};
use vmux_profile::ActiveProfileQuery;
use vmux_transport::{ServiceConnected, ServiceMessageSet, ServiceRequest};

use super::{
    AcpCatalogRead, AcpCatalogReceived, CATALOG_CONCURRENCY, CATALOG_REQUEST_TIMEOUT,
    CatalogBinding, CatalogPhase, CatalogQueued, CatalogStarted, CatalogTimeout, RetiringCatalog,
};
use crate::host::acp::installed::{Checked, InstalledAgent};

pub(super) struct DeliveryPlugin;

impl Plugin for DeliveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (retire, send, receive.after(ServiceMessageSet))
                .chain()
                .in_set(CatalogPhase::Delivery),
        );
    }
}

fn retire(sources: Populated<Entity, With<RetiringCatalog>>, mut commands: Commands) {
    for entity in &sources {
        commands.entity(entity).despawn();
    }
}

fn send(
    operations: Populated<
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
    installed: Query<&Checked, With<InstalledAgent>>,
    profiles: Query<ActiveProfileQuery>,
    connected: Query<(), With<ServiceConnected>>,
    clock: Option<Res<Clock>>,
    mut requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    if connected.is_empty() {
        return;
    }
    let active_profile = profiles.single().ok();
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
        if binding.is_some_and(|(binding, source)| {
            !active_profile.as_ref().is_some_and(|profile| {
                profile.entity == source.profile && profile.directories.0.agents() == source.path
            }) || installed.get(binding.agent).ok() != Some(source)
        }) {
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
            .map_or_else(Instant::now, |clock| clock.now());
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
    mut received: PopulatedMessageReader<AcpCatalogReceived>,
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
    installed: Query<&Checked, With<InstalledAgent>>,
    profiles: Query<ActiveProfileQuery>,
    mut canonical: MessageWriter<CatalogReceived>,
    mut commands: Commands,
) {
    let active_profile = profiles.single().ok();
    for received in received.read() {
        let Some((operation, parent, read, status, binding)) = operations
            .iter()
            .find(|(_, _, read, _, _)| read.wire_id == received.request_id)
        else {
            continue;
        };
        if binding.is_some_and(|(binding, source)| {
            !active_profile.as_ref().is_some_and(|profile| {
                profile.entity == source.profile && profile.directories.0.agents() == source.path
            }) || installed.get(binding.agent).ok() != Some(source)
        }) {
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
            None => Ok(Vec::from(received)),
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
