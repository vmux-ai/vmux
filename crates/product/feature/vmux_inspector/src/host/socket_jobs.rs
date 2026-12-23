use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Read;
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
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};

use crate::platform::{Host, InspectPlatform};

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
        Self(PostMortemSnapshot::try_from(SnapshotFilePath(request.path)))
    }
}

struct SnapshotFilePath(PathBuf);

impl TryFrom<SnapshotFilePath> for PostMortemSnapshot {
    type Error = String;

    fn try_from(input: SnapshotFilePath) -> Result<Self, Self::Error> {
        let metadata = std::fs::symlink_metadata(&input.0).map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err("post-mortem snapshot must be a regular file".to_string());
        }
        if metadata.len() > MAX_POST_MORTEM_BYTES as u64 {
            return Err("post-mortem snapshot exceeds size limit".to_string());
        }
        let mut options = OpenOptions::new();
        options.read(true);
        Host::apply_regular_read_flags(&mut options);
        let file = options.open(&input.0).map_err(|error| error.to_string())?;
        let opened = file.metadata().map_err(|error| error.to_string())?;
        if !opened.file_type().is_file() {
            return Err("post-mortem snapshot must be a regular file".to_string());
        }
        if opened.len() > MAX_POST_MORTEM_BYTES as u64 {
            return Err("post-mortem snapshot exceeds size limit".to_string());
        }
        let mut bytes = Vec::new();
        file.take((MAX_POST_MORTEM_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        Ok(PostMortemArchive::try_from(bytes.as_slice())?.0)
    }
}

type PendingJob<'w, 's, In, Out> = Query<
    'w,
    's,
    (Entity, &'static In, &'static OperationState),
    (With<Operation>, Without<BlockingTaskRunning<Out>>),
>;

fn submit_discovery(
    pending: PendingJob<PendingSocketDiscovery, SocketDiscoveryOutcome>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let dir = job.dir.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let discovered = Host::discover_live_sockets(&dir);
            let mut updated = BTreeMap::new();
            for (stem, path) in discovered {
                let row = match Host::query_socket(&path, &InspectRemoteRequest::Runtimes) {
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
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingSocketDiscovery>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_query(
    pending: PendingJob<PendingSocketQuery, SocketQueryOutcome>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let graph = match Host::query_socket(&job.path, &InspectRemoteRequest::Graph) {
                Ok(InspectRemoteResponse::Graph(graph)) => Some(graph),
                _ => None,
            };
            let world = match Host::query_socket(
                &job.path,
                &InspectRemoteRequest::World(job.world_query),
            ) {
                Ok(InspectRemoteResponse::World(world)) => Ok(world),
                Ok(_) => Err("unexpected world inspect response".to_string()),
                Err(error) => Err(error),
            };
            let trace = match Host::query_socket(
                &job.path,
                &InspectRemoteRequest::Trace(job.trace_query),
            ) {
                Ok(InspectRemoteResponse::Trace(trace)) => Some(trace),
                _ => None,
            };
            let entity_detail = job.selected_entity.map(|selected| {
                match Host::query_socket(&job.path, &InspectRemoteRequest::Entity(selected)) {
                    Ok(InspectRemoteResponse::Entity(detail)) => detail,
                    _ => None,
                }
            });
            let resource_detail = job.selected_resource.map(|name| {
                match Host::query_socket(&job.path, &InspectRemoteRequest::Resource(name)) {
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
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingSocketQuery>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_load_snapshot_file(
    pending: PendingJob<PendingLoadSnapshotFile, LoadSnapshotFileOutcome>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            LoadSnapshotFileOutcome::from(job)
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingLoadSnapshotFile>()
                .try_insert(OperationState::Running);
        }
    }
}
