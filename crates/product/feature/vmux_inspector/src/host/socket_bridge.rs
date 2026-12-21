use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Read;
#[cfg(all(unix, test))]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::inspect::{
    ConnectionStatus, EntityDetail, InspectRemoteRequest, InspectRemoteResponse,
    PluginGraphSnapshot, PostMortemSnapshot, ResourceDetail, RuntimeKind, RuntimeTargetRow,
    TracePage, TraceQuery, WorldInspectQuery, WorldPage,
};
use vmux_ecs::{Operation, OperationTarget, UiEvent, UiIpcSet};
use vmux_inspect::{InspectWatchers, MAX_POST_MORTEM_BYTES, PostMortemArchive};
use vmux_job::{Job, JobPlugin, JobReady, JobRequest, JobResult, JobSet};
use vmux_profile::ServicePaths;

use super::offline_snapshot::OfflineSnapshotProjector;
use super::session::InspectorSession;
use crate::InspectorLoadSnapshotFileRequest;
use crate::platform::{Host, InspectPlatform};

pub(super) struct SocketInspectPlugin;

impl Plugin for SocketInspectPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SocketDiscoveryConfig>()
            .add_plugins(JobPlugin::<(
                SocketDiscoveryJob,
                SocketQueryJob,
                LoadSnapshotFileJob,
            )>::default())
            .add_observer(on_load_snapshot_file)
            .add_systems(
                Update,
                (discover_local_sockets, sync_external_sessions)
                    .chain()
                    .after(UiIpcSet::Dispatch)
                    .before(JobSet::Submit),
            )
            .add_systems(
                Update,
                (
                    apply_socket_discovery,
                    apply_socket_query,
                    apply_load_snapshot_file,
                )
                    .chain()
                    .in_set(JobSet::Apply),
            );
    }
}

#[derive(Component, Clone, Debug, PartialEq)]
pub(super) struct RuntimeTarget(pub(super) RuntimeTargetRow);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(super) struct OnlineSocket(pub(super) PathBuf);

#[derive(Component, Clone, Debug)]
pub(super) struct OfflinePostMortem(pub(super) PostMortemSnapshot);

#[derive(Resource, Default)]
pub(super) struct SocketDiscoveryConfig {
    pub(super) sockets_dir: Option<PathBuf>,
    pub(super) probed: bool,
    pub(super) next_offline_id: u64,
}

#[derive(Component)]
struct PendingSocketQuery {
    generation: u64,
}

#[derive(Clone)]
struct SocketDiscoveryJob {
    dir: PathBuf,
}

impl Job for SocketDiscoveryJob {
    type Output = BTreeMap<String, (RuntimeTargetRow, PathBuf)>;

    fn run(self) -> Self::Output {
        let discovered = Host::discover_live_sockets(&self.dir);
        let mut updated = BTreeMap::new();
        for (stem, path) in discovered {
            let row = match Host::query_socket(&path, &InspectRemoteRequest::Runtimes) {
                Ok(InspectRemoteResponse::Runtimes(mut rows)) if !rows.is_empty() => rows.remove(0),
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
        updated
    }
}

#[derive(Clone)]
struct SocketQueryJob {
    path: PathBuf,
    world_query: WorldInspectQuery,
    trace_query: TraceQuery,
    selected_entity: Option<u64>,
    selected_resource: Option<String>,
}

struct SocketQueryOutput {
    graph: Option<PluginGraphSnapshot>,
    world: Result<WorldPage, String>,
    trace: Option<TracePage>,
    entity_detail: Option<Option<EntityDetail>>,
    resource_detail: Option<Option<ResourceDetail>>,
}

impl Job for SocketQueryJob {
    type Output = SocketQueryOutput;

    fn run(self) -> Self::Output {
        let graph = match Host::query_socket(&self.path, &InspectRemoteRequest::Graph) {
            Ok(InspectRemoteResponse::Graph(graph)) => Some(graph),
            _ => None,
        };
        let world =
            match Host::query_socket(&self.path, &InspectRemoteRequest::World(self.world_query)) {
                Ok(InspectRemoteResponse::World(world)) => Ok(world),
                Ok(_) => Err("unexpected world inspect response".to_string()),
                Err(error) => Err(error),
            };
        let trace =
            match Host::query_socket(&self.path, &InspectRemoteRequest::Trace(self.trace_query)) {
                Ok(InspectRemoteResponse::Trace(trace)) => Some(trace),
                _ => None,
            };
        let entity_detail = self.selected_entity.map(|entity| {
            match Host::query_socket(&self.path, &InspectRemoteRequest::Entity(entity)) {
                Ok(InspectRemoteResponse::Entity(detail)) => detail,
                _ => None,
            }
        });
        let resource_detail = self.selected_resource.map(|name| {
            match Host::query_socket(&self.path, &InspectRemoteRequest::Resource(name)) {
                Ok(InspectRemoteResponse::Resource(detail)) => detail,
                _ => None,
            }
        });
        SocketQueryOutput {
            graph,
            world,
            trace,
            entity_detail,
            resource_detail,
        }
    }
}

#[derive(Clone)]
struct LoadSnapshotFileJob {
    path: PathBuf,
}

impl Job for LoadSnapshotFileJob {
    type Output = Result<PostMortemSnapshot, String>;

    fn run(self) -> Self::Output {
        let metadata = std::fs::symlink_metadata(&self.path).map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err("post-mortem snapshot must be a regular file".to_string());
        }
        if metadata.len() > MAX_POST_MORTEM_BYTES as u64 {
            return Err("post-mortem snapshot exceeds size limit".to_string());
        }
        let mut options = OpenOptions::new();
        options.read(true);
        Host::apply_regular_read_flags(&mut options);
        let file = options
            .open(&self.path)
            .map_err(|error| error.to_string())?;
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

fn discover_local_sockets(
    watchers: Res<InspectWatchers>,
    mut config: ResMut<SocketDiscoveryConfig>,
    mut commands: Commands,
) {
    if watchers.count == 0 {
        config.probed = false;
        return;
    }
    if config.probed {
        return;
    }
    config.probed = true;
    let dir = config
        .sockets_dir
        .clone()
        .unwrap_or_else(ServicePaths::inspect_sockets_dir);
    if let Ok(bundle) = Operation::bundle("inspector.socket.discover") {
        commands.spawn((bundle, JobRequest(SocketDiscoveryJob { dir })));
    }
}

fn apply_socket_discovery(
    mut ready: MessageReader<JobReady<SocketDiscoveryJob>>,
    jobs: Query<&JobResult<SocketDiscoveryJob>>,
    mut existing: Query<(Entity, &mut RuntimeTarget, &mut OnlineSocket)>,
    mut sessions: Query<&mut InspectorSession>,
    mut commands: Commands,
) {
    for event in ready.read() {
        let Ok(result) = jobs.get(event.entity) else {
            continue;
        };
        if let Ok(updated) = &result.0 {
            let mut changed = false;
            let mut seen = std::collections::BTreeSet::new();
            for (entity, mut target, mut socket) in &mut existing {
                match updated.get(&target.0.id) {
                    Some((row, path)) => {
                        seen.insert(target.0.id.clone());
                        if target.0 != *row {
                            target.0 = row.clone();
                            changed = true;
                        }
                        if socket.0 != *path {
                            socket.0 = path.clone();
                            changed = true;
                        }
                    }
                    None => {
                        commands.entity(entity).try_despawn();
                        changed = true;
                    }
                }
            }
            for (id, (row, path)) in updated {
                if !seen.contains(id) {
                    commands.spawn((RuntimeTarget(row.clone()), OnlineSocket(path.clone())));
                    changed = true;
                }
            }
            if changed {
                for mut session in &mut sessions {
                    session.dirty = true;
                }
            }
        }
        commands.entity(event.entity).try_despawn();
    }
}

fn on_load_snapshot_file(
    event: On<UiEvent<InspectorLoadSnapshotFileRequest>>,
    sessions: Query<&InspectorSession>,
    mut commands: Commands,
) {
    let page = event.event_target();
    let Ok(session) = sessions.get(page) else {
        return;
    };
    let path = PathBuf::from(event.payload.path.trim());
    if let Ok(bundle) = Operation::bundle("inspector.snapshot.load_file") {
        commands.spawn((
            bundle,
            OperationTarget::new(page),
            PendingSocketQuery {
                generation: session.runtime_generation,
            },
            JobRequest(LoadSnapshotFileJob { path }),
        ));
    }
}

fn apply_load_snapshot_file(
    mut ready: MessageReader<JobReady<LoadSnapshotFileJob>>,
    jobs: Query<(
        &OperationTarget,
        &PendingSocketQuery,
        &JobResult<LoadSnapshotFileJob>,
    )>,
    mut config: ResMut<SocketDiscoveryConfig>,
    mut sessions: Query<&mut InspectorSession>,
    mut commands: Commands,
) {
    for event in ready.read() {
        let Ok((target, pending, result)) = jobs.get(event.entity) else {
            continue;
        };
        if let Ok(mut session) = sessions.get_mut(target.entity())
            && session.runtime_generation == pending.generation
        {
            match &result.0 {
                Ok(Ok(loaded)) => {
                    let mut loaded = loaded.clone();
                    config.next_offline_id = config.next_offline_id.saturating_add(1);
                    let runtime_id =
                        format!("offline-{}:{}", config.next_offline_id, loaded.runtime.id);
                    loaded.runtime.id = runtime_id.clone();
                    session.active_runtime = runtime_id;
                    session.runtime_generation = session.runtime_generation.wrapping_add(1);
                    session.selected_entity = None;
                    session.selected_resource = None;
                    session.entity_detail = None;
                    session.resource_detail = None;
                    session.selected_trace_seq = None;
                    session.diff = None;
                    session.diff_pending = false;
                    session.compare_before = None;
                    session.compare_after = None;
                    session.compare_live = false;
                    session.remote_refresh_needed = false;
                    session.status_error = None;
                    OfflineSnapshotProjector(&loaded).apply(&mut session);
                    commands.spawn((
                        RuntimeTarget(loaded.runtime.clone()),
                        OfflinePostMortem(loaded),
                    ));
                    session.dirty = true;
                }
                Ok(Err(error)) | Err(error) => {
                    session.status_error = Some(error.clone());
                    session.dirty = true;
                }
            }
        }
        commands.entity(event.entity).try_despawn();
    }
}

fn sync_external_sessions(
    offline_targets: Query<(&RuntimeTarget, &OfflinePostMortem)>,
    socket_targets: Query<(&RuntimeTarget, &OnlineSocket)>,
    mut sessions: Query<(Entity, &mut InspectorSession)>,
    mut commands: Commands,
) {
    for (page, mut session) in &mut sessions {
        if let Some((_, offline)) = offline_targets
            .iter()
            .find(|(target, _)| target.0.id == session.active_runtime)
        {
            if !session.remote_refresh_needed && !session.dirty {
                continue;
            }
            OfflineSnapshotProjector(&offline.0).apply(&mut session);
            continue;
        }
        if !session.remote_refresh_needed {
            continue;
        }
        let Some((_, socket)) = socket_targets
            .iter()
            .find(|(target, _)| target.0.id == session.active_runtime)
        else {
            continue;
        };
        session.remote_refresh_needed = false;
        let job = SocketQueryJob {
            path: socket.0.clone(),
            world_query: WorldInspectQuery {
                search: session.search.clone(),
                component_filter: (!session.component_filter.is_empty())
                    .then(|| session.component_filter.clone()),
                plugin_owner: (!session.plugin_owner.is_empty())
                    .then(|| session.plugin_owner.clone()),
                offset: session.offset,
                limit: 100,
            },
            trace_query: TraceQuery {
                boundary: session.trace_boundary,
                search: session.trace_search.clone(),
                entity: session.trace_entity,
                from_seq: session.trace_from_seq,
                to_seq: session.trace_to_seq,
                limit: 200,
            },
            selected_entity: session.selected_entity,
            selected_resource: session.selected_resource.clone(),
        };
        if let Ok(bundle) = Operation::bundle("inspector.socket.query") {
            commands.spawn((
                bundle,
                OperationTarget::new(page),
                PendingSocketQuery {
                    generation: session.runtime_generation,
                },
                JobRequest(job),
            ));
        }
    }
}

fn apply_socket_query(
    mut ready: MessageReader<JobReady<SocketQueryJob>>,
    jobs: Query<(
        &OperationTarget,
        &PendingSocketQuery,
        &JobResult<SocketQueryJob>,
    )>,
    mut sessions: Query<&mut InspectorSession>,
    mut commands: Commands,
) {
    for event in ready.read() {
        let Ok((target, pending, result)) = jobs.get(event.entity) else {
            continue;
        };
        if let Ok(mut session) = sessions.get_mut(target.entity())
            && session.runtime_generation == pending.generation
        {
            match &result.0 {
                Ok(output) => {
                    if let Some(graph) = &output.graph {
                        session.graph = graph.clone();
                    }
                    match &output.world {
                        Ok(world) => {
                            session.world = world.clone();
                            session.status_error = None;
                        }
                        Err(error) => {
                            session.status_error = Some(error.clone());
                        }
                    }
                    if let Some(trace) = &output.trace {
                        session.trace = trace.clone();
                    }
                    if let Some(detail) = &output.entity_detail {
                        session.entity_detail = detail.clone();
                    }
                    if let Some(detail) = &output.resource_detail {
                        session.resource_detail = detail.clone();
                    }
                }
                Err(error) => {
                    session.status_error = Some(error.clone());
                }
            }
            session.dirty = true;
        }
        commands.entity(event.entity).try_despawn();
    }
}

#[cfg(test)]
pub(super) fn save_post_mortem_for_test(
    path: &std::path::Path,
    archive: &PostMortemArchive,
) -> Result<(), String> {
    let bytes = Vec::<u8>::try_from(archive)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(path, bytes).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::inspect::SnapshotData;

    #[cfg(unix)]
    #[test]
    fn discovers_live_socket_and_reaps_dead_pid_socket() {
        let dir = tempfile::tempdir().unwrap();
        let live_path = dir.path().join(format!("cli-{}.sock", std::process::id()));
        let _listener = crate::platform::bind_private_for_test(&live_path).unwrap();
        let mode = std::fs::metadata(&live_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let stale_path = dir.path().join("mcp-999999.sock");
        std::fs::write(&stale_path, b"").unwrap();

        let live = Host::discover_live_sockets(dir.path());
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].1, live_path);
        assert!(!stale_path.exists());
    }

    #[test]
    fn post_mortem_snapshot_round_trips_as_offline_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run.snapshot.json");
        let archive = PostMortemArchive(PostMortemSnapshot {
            runtime: RuntimeTargetRow {
                id: "cli-42".into(),
                kind: RuntimeKind::Cli,
                label: "CLI".into(),
                target_profile: "cli".into(),
                sdk_revision: "0.0.35".into(),
                pid: 42,
                status: ConnectionStatus::Connected,
                read_only: false,
            },
            graph: PluginGraphSnapshot::default(),
            snapshot: SnapshotData {
                id: "postmortem-cli-42".into(),
                trace_sequence: 5,
                entities: Vec::new(),
                resources: Vec::new(),
                byte_size: 0,
            },
            trace: TracePage::default(),
        });
        save_post_mortem_for_test(&path, &archive).unwrap();
        let loaded = LoadSnapshotFileJob { path }.run().unwrap();
        assert_eq!(loaded.runtime.status, ConnectionStatus::OfflineSnapshot);
        assert!(loaded.runtime.read_only);
        assert_eq!(loaded.snapshot.trace_sequence, 5);
    }

    #[cfg(unix)]
    #[test]
    fn load_post_mortem_rejects_fifo_and_symlink_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe.snapshot.json");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let fifo_err = LoadSnapshotFileJob { path: fifo }.run().unwrap_err();
        assert!(fifo_err.contains("regular file"));

        let real = dir.path().join("real.snapshot.json");
        std::fs::write(&real, b"{}").unwrap();
        let link = dir.path().join("link.snapshot.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let link_err = LoadSnapshotFileJob { path: link }.run().unwrap_err();
        assert!(link_err.contains("regular file"));
    }
}
