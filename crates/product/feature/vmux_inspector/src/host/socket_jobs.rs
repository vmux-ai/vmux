use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_api::inspect::{
    ConnectionStatus, EntityDetail, InspectRemoteRequest, InspectRemoteResponse,
    PluginGraphSnapshot, PostMortemSnapshot, ResourceDetail, RuntimeKind, RuntimeTargetRow,
    TracePage, TraceQuery, WorldInspectQuery, WorldPage,
};
use vmux_ecs::{JobWake, Operation, OperationState};
use vmux_inspect::{MAX_POST_MORTEM_BYTES, PostMortemArchive};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, JobSet, Lane,
};

use crate::platform::{LiveInspectSockets, SocketQueryReply};

pub(super) struct SocketJobsPlugin;

impl Plugin for SocketJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<SocketDiscoveryOutcome>::default(),
            BlockingTaskPlugin::<SocketQueryOutcome>::default(),
            BlockingTaskPlugin::<LoadSnapshotFileOutcome>::default(),
        ))
        .add_systems(
            Update,
            (submit_discovery, submit_query, submit_load_snapshot_file).in_set(JobSet::Submit),
        );
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct PendingSocketDiscovery {
    pub(super) dir: PathBuf,
}

#[derive(Component)]
pub(super) struct SocketDiscoveryOutcome(pub(super) BTreeMap<String, (RuntimeTargetRow, PathBuf)>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct PendingSocketQuery {
    pub(super) path: PathBuf,
    pub(super) world_query: WorldInspectQuery,
    pub(super) trace_query: TraceQuery,
    pub(super) selected_entity: Option<u64>,
    pub(super) selected_resource: Option<String>,
}

pub(super) struct SocketQueryOutput {
    pub(super) graph: Option<PluginGraphSnapshot>,
    pub(super) world: Result<WorldPage, String>,
    pub(super) trace: Option<TracePage>,
    pub(super) entity_detail: Option<Option<EntityDetail>>,
    pub(super) resource_detail: Option<Option<ResourceDetail>>,
}

#[derive(Component)]
pub(super) struct SocketQueryOutcome(pub(super) SocketQueryOutput);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct PendingLoadSnapshotFile {
    pub(super) path: PathBuf,
}

#[derive(Component)]
pub(super) struct LoadSnapshotFileOutcome(pub(super) Result<PostMortemSnapshot, String>);

impl From<PendingLoadSnapshotFile> for LoadSnapshotFileOutcome {
    fn from(request: PendingLoadSnapshotFile) -> Self {
        let bytes =
            match vmux_path::BoundedFile::read_regular(&request.path, MAX_POST_MORTEM_BYTES as u64)
            {
                Ok(bytes) => bytes,
                Err(error) => return Self(Err(error.to_string())),
            };
        match PostMortemArchive::try_from(bytes.as_slice()) {
            Ok(archive) => Self(Ok(archive.0)),
            Err(error) => Self(Err(error)),
        }
    }
}

fn submit_discovery(
    pending: Populated<
        (Entity, &PendingSocketDiscovery, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<SocketDiscoveryOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let dir = job.dir.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let discovered = LiveInspectSockets::from(dir.as_path()).0;
                let mut updated = BTreeMap::new();
                for (stem, path) in discovered {
                    let row = match SocketQueryReply::try_from((
                        path.as_path(),
                        &InspectRemoteRequest::Runtimes,
                    ))
                    .map(|reply| reply.0)
                    {
                        Ok(InspectRemoteResponse::Runtimes(mut rows)) if !rows.is_empty() => {
                            rows.remove(0)
                        }
                        _ => {
                            let (kind, label, profile) = if stem.starts_with("mcp-") {
                                (RuntimeKind::Mcp, "MCP", "mcp")
                            } else if stem.starts_with("mobile-") {
                                (RuntimeKind::Mobile, "Mobile", "mobile")
                            } else {
                                (RuntimeKind::Cli, "CLI", "cli")
                            };
                            let pid = stem
                                .rsplit_once('-')
                                .and_then(|(_, raw)| raw.parse::<u32>().ok())
                                .unwrap_or(0);
                            RuntimeTargetRow {
                                id: stem,
                                kind,
                                label: label.to_string(),
                                target_profile: profile.to_string(),
                                sdk_revision: env!("CARGO_PKG_VERSION").to_string(),
                                pid,
                                status: ConnectionStatus::Connected,
                                read_only: true,
                            }
                        }
                    };
                    updated.insert(row.id.clone(), (row, path));
                }
                SocketDiscoveryOutcome(updated)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingSocketDiscovery>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_query(
    pending: Populated<
        (Entity, &PendingSocketQuery, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<SocketQueryOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let graph = match SocketQueryReply::try_from((
                    job.path.as_path(),
                    &InspectRemoteRequest::Graph,
                ))
                .map(|reply| reply.0)
                {
                    Ok(InspectRemoteResponse::Graph(graph)) => Some(graph),
                    _ => None,
                };
                let world = match SocketQueryReply::try_from((
                    job.path.as_path(),
                    &InspectRemoteRequest::World(job.world_query),
                ))
                .map(|reply| reply.0)
                {
                    Ok(InspectRemoteResponse::World(world)) => Ok(world),
                    Ok(_) => Err("unexpected world inspect response".to_string()),
                    Err(error) => Err(error),
                };
                let trace = match SocketQueryReply::try_from((
                    job.path.as_path(),
                    &InspectRemoteRequest::Trace(job.trace_query),
                ))
                .map(|reply| reply.0)
                {
                    Ok(InspectRemoteResponse::Trace(trace)) => Some(trace),
                    _ => None,
                };
                let entity_detail = job.selected_entity.map(|selected| {
                    match SocketQueryReply::try_from((
                        job.path.as_path(),
                        &InspectRemoteRequest::Entity(selected),
                    ))
                    .map(|reply| reply.0)
                    {
                        Ok(InspectRemoteResponse::Entity(detail)) => detail,
                        _ => None,
                    }
                });
                let resource_detail = job.selected_resource.map(|name| {
                    match SocketQueryReply::try_from((
                        job.path.as_path(),
                        &InspectRemoteRequest::Resource(name),
                    ))
                    .map(|reply| reply.0)
                    {
                        Ok(InspectRemoteResponse::Resource(detail)) => detail,
                        _ => None,
                    }
                });
                SocketQueryOutcome(SocketQueryOutput {
                    graph,
                    world,
                    trace,
                    entity_detail,
                    resource_detail,
                })
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingSocketQuery>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_load_snapshot_file(
    pending: Populated<
        (Entity, &PendingLoadSnapshotFile, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<LoadSnapshotFileOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| LoadSnapshotFileOutcome::from(job),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingLoadSnapshotFile>()
                .try_insert(OperationState::Running);
        }
    }
}
