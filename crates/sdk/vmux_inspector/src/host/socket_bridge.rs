use std::collections::BTreeSet;
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::inspect::{
    PostMortemSnapshot, RuntimeTargetRow, SnapshotSummary, TraceQuery, WorldInspectQuery, WorldPage,
};
use vmux_ecs::{
    OperationBundle, OperationTarget, PageHydration, PageHydrationSet, PageHydrationState,
};
#[cfg(test)]
use vmux_inspect::PostMortemArchive;
use vmux_inspect::Watchers;
use vmux_job::{JobSet, WorkerTaskFailed};
use vmux_profile::ServicePaths;

use super::InspectorStage;
use super::offline_snapshot::{
    EntityDetailView, OfflineSummaryView, ResourceDetailView, WorldPageView,
};
use super::session::Session;
use super::socket_jobs::{
    LoadSnapshotFileOutcome, PendingLoadSnapshotFile, PendingSocketDiscovery, PendingSocketQuery,
    SocketDiscoveryOutcome, SocketJobsPlugin, SocketQueryOutcome,
};
use crate::{InspectorPlugin, LoadSnapshotFileRequest};

pub(super) struct SocketInspectPlugin;

impl Plugin for SocketInspectPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SocketJobsPlugin)
            .add_systems(Update, load_snapshot_file.in_set(InspectorStage::Handle))
            .add_systems(
                Update,
                (discover_local_sockets, sync_external_sessions)
                    .chain()
                    .in_set(InspectorStage::Sync)
                    .after(PageHydrationSet::Complete)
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
        let world = app.world_mut();
        if world
            .query::<&SocketDiscoveryConfig>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Socket discovery config"),
                SocketDiscoveryConfig::default(),
            ));
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq)]
pub(super) struct RuntimeTarget(pub(super) RuntimeTargetRow);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(super) struct OnlineSocket(pub(super) PathBuf);

#[derive(Component, Clone, Debug)]
pub(super) struct OfflinePostMortem(pub(super) PostMortemSnapshot);

#[derive(Component, Default)]
pub(super) struct SocketDiscoveryConfig {
    pub(super) sockets_dir: Option<PathBuf>,
    pub(super) probed: bool,
    pub(super) next_offline_id: u64,
}

#[derive(Component)]
struct PendingSocketGeneration {
    generation: u64,
}

fn discover_local_sockets(
    hydration: Query<&PageHydration<InspectorPlugin>>,
    watchers: Query<&Watchers>,
    If(mut config): If<Single<&mut SocketDiscoveryConfig>>,
    mut commands: Commands,
) {
    if hydration
        .single()
        .is_ok_and(|state| state.state == PageHydrationState::Dormant)
    {
        return;
    }
    if watchers.single().map_or(0, |w| w.count) == 0 {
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
        .unwrap_or_else(|| ServicePaths::from(()).dir.join("inspect"));
    if let Ok(bundle) = OperationBundle::try_new("inspector.socket.discover") {
        commands.spawn((bundle, PendingSocketDiscovery { dir }));
    }
}

fn apply_socket_discovery(
    jobs: Populated<
        (
            Entity,
            Option<&SocketDiscoveryOutcome>,
            Option<&WorkerTaskFailed<SocketDiscoveryOutcome>>,
        ),
        Or<(
            With<SocketDiscoveryOutcome>,
            With<WorkerTaskFailed<SocketDiscoveryOutcome>>,
        )>,
    >,
    mut existing: Query<(Entity, &mut RuntimeTarget, &mut OnlineSocket)>,
    mut sessions: Query<&mut Session>,
    mut commands: Commands,
) {
    for (entity, outcome, _failed) in &jobs {
        if let Some(outcome) = outcome {
            let updated = &outcome.0;
            let mut changed = false;
            let mut seen = BTreeSet::new();
            for (target_entity, mut target, mut socket) in &mut existing {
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
                        commands.entity(target_entity).try_despawn();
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
        commands.entity(entity).try_despawn();
    }
}

fn load_snapshot_file(
    mut requests: PopulatedMessageReader<LoadSnapshotFileRequest>,
    sessions: Query<&Session>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let page = request.target;
        let Ok(session) = sessions.get(page) else {
            continue;
        };
        let path = PathBuf::from(request.path.trim());
        if let Ok(bundle) = OperationBundle::try_new("inspector.snapshot.load_file") {
            commands.spawn((
                bundle,
                OperationTarget::new(page),
                PendingSocketGeneration {
                    generation: session.runtime_generation,
                },
                PendingLoadSnapshotFile { path },
            ));
        }
    }
}

fn apply_load_snapshot_file(
    jobs: Populated<
        (
            Entity,
            &OperationTarget,
            &PendingSocketGeneration,
            Option<&LoadSnapshotFileOutcome>,
            Option<&WorkerTaskFailed<LoadSnapshotFileOutcome>>,
        ),
        Or<(
            With<LoadSnapshotFileOutcome>,
            With<WorkerTaskFailed<LoadSnapshotFileOutcome>>,
        )>,
    >,
    If(mut config): If<Single<&mut SocketDiscoveryConfig>>,
    mut sessions: Query<&mut Session>,
    mut commands: Commands,
) {
    for (entity, target, pending, outcome, failed) in &jobs {
        if let Ok(mut session) = sessions.get_mut(target.entity())
            && session.runtime_generation == pending.generation
        {
            match (outcome, failed) {
                (Some(LoadSnapshotFileOutcome(Ok(loaded))), _) => {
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
                    session.graph = loaded.graph.clone();
                    session.trace = loaded.trace.clone();
                    session.world = WorldPage::from(WorldPageView(&loaded, &session));
                    session.entity_detail =
                        Option::from(EntityDetailView(&loaded, session.selected_entity));
                    session.resource_detail = Option::from(ResourceDetailView(
                        &loaded,
                        session.selected_resource.as_deref(),
                    ));
                    session.snapshots = vec![SnapshotSummary::from(OfflineSummaryView(&loaded))];
                    commands.spawn((
                        RuntimeTarget(loaded.runtime.clone()),
                        OfflinePostMortem(loaded),
                    ));
                    session.dirty = true;
                }
                (Some(LoadSnapshotFileOutcome(Err(error))), _) => {
                    session.status_error = Some(error.clone());
                    session.dirty = true;
                }
                (None, Some(failed)) => {
                    session.status_error = Some(failed.error.to_string());
                    session.dirty = true;
                }
                (None, None) => {}
            }
        }
        commands.entity(entity).try_despawn();
    }
}

fn sync_external_sessions(
    offline_targets: Query<(&RuntimeTarget, &OfflinePostMortem)>,
    socket_targets: Query<(&RuntimeTarget, &OnlineSocket)>,
    mut sessions: Populated<(Entity, &mut Session)>,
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
            session.graph = offline.0.graph.clone();
            session.trace = offline.0.trace.clone();
            session.world = WorldPage::from(WorldPageView(&offline.0, &session));
            session.entity_detail =
                Option::from(EntityDetailView(&offline.0, session.selected_entity));
            session.resource_detail = Option::from(ResourceDetailView(
                &offline.0,
                session.selected_resource.as_deref(),
            ));
            session.snapshots = vec![SnapshotSummary::from(OfflineSummaryView(&offline.0))];
            session.remote_refresh_needed = false;
            session.dirty = true;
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
        let query = PendingSocketQuery {
            path: socket.0.clone(),
            world_query: WorldInspectQuery {
                search: session.search.clone(),
                component_filter: (!session.component_filter.is_empty())
                    .then(|| session.component_filter.clone()),
                plugin_owner: (!session.plugin_owner.is_empty())
                    .then(|| session.plugin_owner.clone()),
                offset: session.offset,
                limit: session.entity_limit.clamp(100, 250),
            },
            trace_query: TraceQuery {
                boundary: session.trace_boundary,
                search: session.trace_search.clone(),
                entity: session.trace_entity,
                from_seq: session.trace_from_seq,
                to_seq: session.trace_to_seq,
                limit: session.trace_limit.clamp(200, 500),
            },
            selected_entity: session.selected_entity,
            selected_resource: session.selected_resource.clone(),
        };
        if let Ok(bundle) = OperationBundle::try_new("inspector.socket.query") {
            commands.spawn((
                bundle,
                OperationTarget::new(page),
                PendingSocketGeneration {
                    generation: session.runtime_generation,
                },
                query,
            ));
        }
    }
}

fn apply_socket_query(
    jobs: Populated<
        (
            Entity,
            &OperationTarget,
            &PendingSocketGeneration,
            Option<&SocketQueryOutcome>,
            Option<&WorkerTaskFailed<SocketQueryOutcome>>,
        ),
        Or<(
            With<SocketQueryOutcome>,
            With<WorkerTaskFailed<SocketQueryOutcome>>,
        )>,
    >,
    mut sessions: Query<&mut Session>,
    mut commands: Commands,
) {
    for (entity, target, pending, outcome, failed) in &jobs {
        if let Ok(mut session) = sessions.get_mut(target.entity())
            && session.runtime_generation == pending.generation
        {
            match (outcome, failed) {
                (Some(outcome), _) => {
                    let output = &outcome.0;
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
                (None, Some(failed)) => {
                    session.status_error = Some(failed.error.to_string());
                }
                (None, None) => {}
            }
            session.dirty = true;
        }
        commands.entity(entity).try_despawn();
    }
}

#[cfg(test)]
pub(super) fn save_post_mortem_for_test(
    path: &Path,
    archive: &PostMortemArchive,
) -> Result<(), String> {
    let bytes = Vec::<u8>::try_from(archive)?;
    vmux_path::AtomicPublication::from((
        path,
        bytes.as_slice(),
        vmux_path::SecurePath::PRIVATE_FILE_MODE,
    ))
    .result
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    #[cfg(unix)]
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::{PermissionsExt, symlink};
    #[cfg(unix)]
    use std::process;

    use super::*;
    #[cfg(unix)]
    use crate::platform::LiveInspectSockets;
    use vmux_api::inspect::{
        ConnectionStatus, PluginGraphSnapshot, RuntimeKind, SnapshotData, TracePage,
    };
    use vmux_test::TempDir;

    #[cfg(unix)]
    #[test]
    fn discovers_live_socket_and_reaps_dead_pid_socket() {
        let dir = TempDir::new("vmux-inspector-live").unwrap();
        let live_path = dir.join(format!("cli-{}.sock", process::id()));
        let _listener = crate::platform::bind_private_for_test(&live_path).unwrap();
        let mode = fs::metadata(&live_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let stale_path = dir.write_file("mcp-999999.sock", b"").unwrap();

        let live = LiveInspectSockets::from(dir.path()).0;
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].1, live_path);
        assert!(!stale_path.exists());
    }

    #[test]
    fn post_mortem_snapshot_round_trips_as_offline_read_only() {
        let dir = TempDir::new("vmux-inspector-pm").unwrap();
        let path = dir.join("run.snapshot.json");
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
        let loaded = LoadSnapshotFileOutcome::from(PendingLoadSnapshotFile { path })
            .0
            .unwrap();
        assert_eq!(loaded.runtime.status, ConnectionStatus::OfflineSnapshot);
        assert!(loaded.runtime.read_only);
        assert_eq!(loaded.snapshot.trace_sequence, 5);
    }

    #[cfg(unix)]
    #[test]
    fn load_post_mortem_rejects_fifo_and_symlink_without_blocking() {
        let dir = TempDir::new("vmux-inspector-fifo").unwrap();
        let fifo = dir.join("pipe.snapshot.json");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let fifo_err = LoadSnapshotFileOutcome::from(PendingLoadSnapshotFile { path: fifo })
            .0
            .unwrap_err();
        assert!(fifo_err.contains("regular file"));

        let real = dir.write_file("real.snapshot.json", b"{}").unwrap();
        let link = dir.join("link.snapshot.json");
        symlink(&real, &link).unwrap();
        let link_err = LoadSnapshotFileOutcome::from(PendingLoadSnapshotFile { path: link })
            .0
            .unwrap_err();
        assert!(link_err.contains("regular file"));
    }
}
