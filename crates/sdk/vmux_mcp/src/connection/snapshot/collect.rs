use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_ecs::{
    AsyncIoTask, EntityTarget, JobWake, OperationBundle, OperationRetained, TaskError, TaskPoll,
};
use vmux_profile::mcp_credentials::{McpCredentialTransactionFuture, McpCredentialsLoaded};

use super::super::{McpCatalogServer, auth};
use super::{
    CredentialLease, CredentialLeaseTask, CredentialReadOutcome, CredentialReadTask,
    PendingCredentialRead, Reading, Ready, Refused, SnapshotContext, SnapshotMcp, SnapshotPaths,
    Stage,
};
use crate::{McpResolveOutcome, PendingMcpResolve, ResolvedServers};
use vmux_tool::Store;
use vmux_tool::storage::StoreLease;

pub(super) struct CollectPlugin;

impl Plugin for CollectPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Manifest, Phase::Credentials)
                .chain()
                .in_set(Stage::Collect),
        )
        .add_systems(
            Update,
            (store_lease, resolve, manifest)
                .chain()
                .in_set(Phase::Manifest),
        )
        .add_systems(
            Update,
            (lease, poll_lease, schedule, poll_credentials)
                .chain()
                .in_set(Phase::Credentials),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Manifest,
    Credentials,
}

fn store_lease(
    snapshots: Query<
        (Entity, &Store, Option<&TaskError<StoreLease>>),
        (
            With<SnapshotContext>,
            With<SnapshotPaths>,
            Without<StoreLease>,
            Without<AsyncIoTask<StoreLease>>,
            Without<SnapshotMcp>,
            Without<Ready>,
            Without<Refused>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, store, error) in &snapshots {
        if let Some(error) = error {
            commands
                .entity(entity)
                .remove::<TaskError<StoreLease>>()
                .insert((SnapshotMcp(Err(error.to_string())), Ready));
            continue;
        }
        let store = store.clone();
        commands
            .entity(entity)
            .insert(AsyncIoTask::spawn(async move {
                Ok::<_, String>(StoreLease {
                    _lease: store.execution.lease_async().await,
                })
            }));
    }
}

fn resolve(
    snapshots: Query<
        (Entity, &SnapshotPaths),
        (
            With<SnapshotContext>,
            With<StoreLease>,
            Without<PendingMcpResolve>,
            Without<McpResolveOutcome>,
            Without<SnapshotMcp>,
            Without<Ready>,
            Without<Refused>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, paths) in &snapshots {
        commands.entity(entity).insert(PendingMcpResolve {
            config_dir: paths.config_dir.clone(),
            profile_dir: paths.profile_dir.clone(),
            cwd: None,
            agent_id: None,
            env: Vec::new(),
        });
    }
}

fn manifest(
    snapshots: Query<
        (Entity, &McpResolveOutcome, &ResolvedServers, Has<Refused>),
        With<SnapshotContext>,
    >,
    mut commands: Commands,
) {
    for (entity, result, servers, refused) in &snapshots {
        let resolved = if result.diagnostics.is_empty() {
            Ok(servers.0.clone())
        } else {
            Err(result.diagnostics.join("; "))
        };
        let failed = resolved.is_err();
        commands
            .entity(entity)
            .remove::<(McpResolveOutcome, ResolvedServers)>()
            .insert(SnapshotMcp(resolved));
        if refused || failed {
            commands.entity(entity).insert(Ready);
        }
    }
}

fn lease(
    snapshots: Query<
        (Entity, &auth::Credentials),
        (
            With<SnapshotMcp>,
            Without<CredentialLease>,
            Without<CredentialLeaseTask>,
            Without<Ready>,
            Without<Refused>,
        ),
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, credentials) in &snapshots {
        let access = credentials.0.access.clone();
        let waker = waker.clone();
        commands
            .entity(entity)
            .insert(CredentialLeaseTask(IoTaskPool::get().spawn(async move {
                let result = McpCredentialTransactionFuture::from(&access)
                    .await
                    .map(|lease| CredentialLease { _lease: lease })
                    .map_err(|error| error.to_string());
                if let Some(waker) = waker {
                    waker.wake();
                }
                result
            })));
    }
}

fn schedule(
    snapshots: Query<
        (Entity, &SnapshotMcp, &auth::Credentials),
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
    for (entity, resolved, credentials) in &snapshots {
        if resolved.0.is_err() {
            commands.entity(entity).insert(Ready);
            continue;
        }
        for (server_entity, server) in &catalog {
            commands.spawn((
                OperationBundle::named("mcp.credential.read").running(),
                OperationRetained,
                EntityTarget::<SnapshotContext>::new(entity),
                EntityTarget::<McpCatalogServer>::new(server_entity),
                PendingCredentialRead {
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
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        let Some(result) = poll.poll(&mut task.0) else {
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
            &PendingCredentialRead,
        ),
        Without<CredentialReadTask>,
    >,
    snapshots: Query<(), (With<SnapshotContext>, Without<Refused>)>,
    catalog: Query<Ref<McpCatalogServer>>,
    servers: Query<&EntityTarget<McpCatalogServer>>,
    mut tasks: Query<(Entity, &mut CredentialReadTask)>,
    wake: Option<Res<JobWake>>,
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
                .remove::<PendingCredentialRead>()
                .insert(CredentialReadOutcome(Err(
                    "MCP credential read canceled".into()
                )));
            continue;
        }
        let request = PendingCredentialRead {
            id: request.id.clone(),
            source_tick: request.source_tick,
            storage: request.storage.clone(),
        };
        let task_waker = wake.as_deref().map(|wake| wake.0.clone());
        commands
            .entity(entity)
            .insert(CredentialReadTask(IoTaskPool::get().spawn(async move {
                let result =
                    McpCredentialsLoaded::try_from((&request.storage, request.id.as_str()))
                        .map(|loaded| loaded.0.map(super::SecretHandle))
                        .map_err(|error| error.to_string());
                if let Some(waker) = task_waker {
                    waker.wake();
                }
                result
            })));
    }
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        let Some(result) = poll.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<CredentialReadTask>()
            .insert(CredentialReadOutcome(result));
    }
}
