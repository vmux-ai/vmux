use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use vmux_ecs::{EntityTarget, Operation, OperationRetained};

use super::super::{McpCatalogServer, auth};
use super::{
    CredentialLease, CredentialLeaseTask, CredentialReadRequest, CredentialReadResult,
    CredentialReadTask, Reading, Ready, Refused, SnapshotContext, SnapshotManifest, Stage,
};
use crate::storage::ReadResult;

pub(super) struct CollectPlugin;

impl Plugin for CollectPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (manifest, lease, poll_lease, schedule, poll_credentials)
                .chain()
                .in_set(Stage::Collect),
        );
    }
}

fn manifest(
    snapshots: Query<(Entity, &ReadResult, Has<Refused>), With<SnapshotContext>>,
    mut commands: Commands,
) {
    for (entity, result, refused) in &snapshots {
        commands
            .entity(entity)
            .remove::<ReadResult>()
            .insert(SnapshotManifest(result.0.clone()));
        if refused || result.0.is_err() {
            commands.entity(entity).insert(Ready);
        }
    }
}

fn lease(
    snapshots: Query<
        (Entity, &auth::Credentials),
        (
            With<SnapshotManifest>,
            Without<CredentialLease>,
            Without<CredentialLeaseTask>,
            Without<Ready>,
            Without<Refused>,
        ),
    >,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, credentials) in &snapshots {
        let access = credentials.0.access.clone();
        let waker = waker.clone();
        commands
            .entity(entity)
            .insert(CredentialLeaseTask(IoTaskPool::get().spawn(async move {
                let result = access
                    .transaction()
                    .await
                    .map(|lease| CredentialLease { _lease: lease });
                if let Some(waker) = waker {
                    waker.wake();
                }
                result
            })));
    }
}

fn schedule(
    snapshots: Query<
        (Entity, &SnapshotManifest, &auth::Credentials),
        (
            With<CredentialLease>,
            Without<Reading>,
            Without<Refused>,
            Without<Ready>,
        ),
    >,
    catalog: Query<(Entity, Ref<McpCatalogServer>)>,
    mut commands: Commands,
) {
    for (entity, manifest, credentials) in &snapshots {
        if manifest.0.is_err() {
            commands.entity(entity).insert(Ready);
            continue;
        }
        for (server_entity, server) in &catalog {
            commands.spawn((
                Operation::bundle("mcp.credential.read").unwrap().running(),
                OperationRetained,
                EntityTarget::<SnapshotContext>::new(entity),
                EntityTarget::<McpCatalogServer>::new(server_entity),
                CredentialReadRequest {
                    id: server.id.clone(),
                    source_tick: server.last_changed(),
                    storage: credentials.0.storage.clone(),
                },
            ));
        }
        commands.entity(entity).insert(Reading);
    }
}

fn poll_lease(
    mut tasks: Query<(Entity, &mut CredentialLeaseTask)>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let waker = wake
        .as_deref()
        .map(|wake| &wake.0)
        .unwrap_or(std::task::Waker::noop());
    let mut context = Context::from_waker(waker);
    for (entity, mut task) in &mut tasks {
        let Poll::Ready(result) = Pin::new(&mut task.0).poll(&mut context) else {
            continue;
        };
        commands.entity(entity).remove::<CredentialLeaseTask>();
        match result {
            Ok(lease) => {
                commands.entity(entity).insert(lease);
            }
            Err(error) => {
                commands.entity(entity).insert((Refused(error), Ready));
            }
        }
    }
}

fn poll_credentials(
    requests: Query<
        (
            Entity,
            &EntityTarget<SnapshotContext>,
            &CredentialReadRequest,
        ),
        Without<CredentialReadTask>,
    >,
    snapshots: Query<(), (With<SnapshotContext>, Without<Refused>)>,
    catalog: Query<Ref<McpCatalogServer>>,
    servers: Query<&EntityTarget<McpCatalogServer>>,
    mut tasks: Query<(Entity, &mut CredentialReadTask)>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, parent, request) in &requests {
        let current = servers.get(entity).is_ok_and(|target| {
            catalog
                .get(vmux_ecs::EntityTargetOps(*target).entity())
                .is_ok_and(|server| {
                    server.id == request.id && server.last_changed() == request.source_tick
                })
        });
        if !snapshots.contains(vmux_ecs::EntityTargetOps(*parent).entity()) || !current {
            commands
                .entity(entity)
                .remove::<CredentialReadRequest>()
                .insert(CredentialReadResult(Err(
                    "MCP credential read canceled".into()
                )));
            continue;
        }
        let request = CredentialReadRequest {
            id: request.id.clone(),
            source_tick: request.source_tick,
            storage: request.storage.clone(),
        };
        let task_waker = wake.as_deref().map(|wake| wake.0.clone());
        commands
            .entity(entity)
            .insert(CredentialReadTask(IoTaskPool::get().spawn(async move {
                let result = super::CredentialReadRequestOps(&request).load();
                if let Some(waker) = task_waker {
                    waker.wake();
                }
                result
            })));
    }
    let waker = wake
        .as_deref()
        .map(|wake| &wake.0)
        .unwrap_or(std::task::Waker::noop());
    let mut context = Context::from_waker(waker);
    for (entity, mut task) in &mut tasks {
        let Poll::Ready(result) = Pin::new(&mut task.0).poll(&mut context) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<CredentialReadTask>()
            .insert(CredentialReadResult(result));
    }
}
