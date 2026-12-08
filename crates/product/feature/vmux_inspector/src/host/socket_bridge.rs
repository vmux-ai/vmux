use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_api::inspect::{
    ComponentValueRow, ConnectionStatus, EntityDetail, InspectRemoteRequest, InspectRemoteResponse,
    PluginGraphSnapshot, PostMortemSnapshot, ResourceDetail, ResourceSummaryRow, RuntimeKind,
    RuntimeTargetRow, SnapshotSummary, TracePage, TraceQuery, WorldInspectQuery, WorldPage,
    WorldSummary,
};
use vmux_ecs::{Operation, OperationTarget};
use vmux_inspect::{InspectWatchers, TypeName};
use vmux_job::{Job, JobPlugin, JobReady, JobRequest, JobResult, JobSet};
use vmux_profile::ServicePaths;

use super::session::InspectorSession;
use crate::InspectorLoadSnapshotFileRequest;
use crate::driver::InspectSocketIo;

pub(super) struct SocketInspectPlugin;

impl Plugin for SocketInspectPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ExternalRuntimeCatalog>()
            .add_plugins(JobPlugin::<(SocketDiscoveryJob, SocketQueryJob)>::default())
            .add_observer(on_load_snapshot_file)
            .add_systems(
                Update,
                (discover_local_sockets, sync_external_sessions)
                    .chain()
                    .before(JobSet::Submit),
            )
            .add_systems(
                Update,
                (apply_socket_discovery, apply_socket_query)
                    .chain()
                    .in_set(JobSet::Apply),
            );
    }
}

#[derive(Resource, Default)]
pub(super) struct ExternalRuntimeCatalog {
    pub(super) sockets: BTreeMap<String, (RuntimeTargetRow, PathBuf)>,
    pub(super) offline: BTreeMap<String, PostMortemSnapshot>,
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
        let discovered = InspectSocketIo::discover_live_sockets(&self.dir);
        let mut updated = BTreeMap::new();
        for (stem, path) in discovered {
            let row = match InspectSocketIo::query_socket(&path, &InspectRemoteRequest::Runtimes) {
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
        let graph = match InspectSocketIo::query_socket(&self.path, &InspectRemoteRequest::Graph) {
            Ok(InspectRemoteResponse::Graph(graph)) => Some(graph),
            _ => None,
        };
        let world = match InspectSocketIo::query_socket(
            &self.path,
            &InspectRemoteRequest::World(self.world_query),
        ) {
            Ok(InspectRemoteResponse::World(world)) => Ok(world),
            Ok(_) => Err("unexpected world inspect response".to_string()),
            Err(error) => Err(error),
        };
        let trace = match InspectSocketIo::query_socket(
            &self.path,
            &InspectRemoteRequest::Trace(self.trace_query),
        ) {
            Ok(InspectRemoteResponse::Trace(trace)) => Some(trace),
            _ => None,
        };
        let entity_detail =
            self.selected_entity.map(|entity| {
                match InspectSocketIo::query_socket(
                    &self.path,
                    &InspectRemoteRequest::Entity(entity),
                ) {
                    Ok(InspectRemoteResponse::Entity(detail)) => detail,
                    _ => None,
                }
            });
        let resource_detail =
            self.selected_resource.map(|name| {
                match InspectSocketIo::query_socket(
                    &self.path,
                    &InspectRemoteRequest::Resource(name),
                ) {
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

struct OfflineSnapshotView<'a>(&'a PostMortemSnapshot);

impl OfflineSnapshotView<'_> {
    fn world_page(&self, session: &InspectorSession) -> WorldPage {
        let search = session.search.to_ascii_lowercase();
        let comp = session.component_filter.to_ascii_lowercase();
        let matching: Vec<_> = self
            .0
            .snapshot
            .entities
            .iter()
            .filter(|e| {
                let has_c = |q: &str| {
                    e.summary
                        .components
                        .iter()
                        .any(|c| c.to_ascii_lowercase().contains(q))
                };
                (search.is_empty()
                    || e.name.to_ascii_lowercase().contains(&search)
                    || has_c(&search))
                    && (comp.is_empty() || has_c(&comp))
            })
            .map(|entry| entry.summary.clone())
            .collect();
        let total_matching = matching.len() as u64;
        let entities = matching
            .into_iter()
            .skip(session.offset as usize)
            .take(250)
            .collect();
        let resources = self
            .0
            .snapshot
            .resources
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let meta = SnapshotValueMeta(&e.value_json);
                ResourceSummaryRow {
                    id: i as u64,
                    name: e.name.clone(),
                    short_name: TypeName(&e.name).short(),
                    reflected: meta.is_reflected(),
                    redacted: meta.is_redacted(),
                    size_bytes: e.value_json.len() as u64,
                }
            })
            .collect();
        WorldPage {
            summary: WorldSummary {
                entity_count: self.0.snapshot.entities.len() as u64,
                resource_count: self.0.snapshot.resources.len() as u64,
                ..Default::default()
            },
            entities,
            total_matching,
            offset: session.offset,
            limit: 250,
            resources,
            ..Default::default()
        }
    }

    fn entity_detail(&self, selected: Option<u64>) -> Option<EntityDetail> {
        let entity = selected?;
        let entry = self
            .0
            .snapshot
            .entities
            .iter()
            .find(|e| e.entity == entity)?;
        let components = entry
            .components
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let meta = SnapshotValueMeta(&c.value_json);
                ComponentValueRow {
                    id: i as u64,
                    name: c.name.clone(),
                    short_name: TypeName(&c.name).short(),
                    storage: "Snapshot".to_string(),
                    size_bytes: c.value_json.len() as u64,
                    reflected: meta.is_reflected(),
                    redacted: meta.is_redacted(),
                    added_tick: 0,
                    changed_tick: 0,
                    value_json: c.value_json.clone(),
                }
            })
            .collect();
        Some(EntityDetail {
            entity: entry.entity,
            name: entry.name.clone(),
            components,
            relationships: Vec::new(),
            source_file: None,
        })
    }
}

struct SnapshotValueMeta<'a>(&'a str);

impl SnapshotValueMeta<'_> {
    fn is_redacted(&self) -> bool {
        self.0.contains("[REDACTED]") || self.0.starts_with("[REDACTED:")
    }

    fn is_reflected(&self) -> bool {
        !self.0.is_empty() && !self.is_redacted() && !self.0.starts_with("<opaque ")
    }
}

fn discover_local_sockets(
    watchers: Res<InspectWatchers>,
    mut catalog: ResMut<ExternalRuntimeCatalog>,
    mut commands: Commands,
) {
    if watchers.count == 0 {
        catalog.probed = false;
        return;
    }
    if catalog.probed {
        return;
    }
    catalog.probed = true;
    let dir = catalog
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
    mut catalog: ResMut<ExternalRuntimeCatalog>,
    mut sessions: Query<&mut InspectorSession>,
    mut commands: Commands,
) {
    for event in ready.read() {
        let Ok(result) = jobs.get(event.entity) else {
            continue;
        };
        if let Ok(updated) = &result.0
            && updated.keys().ne(catalog.sockets.keys())
        {
            catalog.sockets = updated.clone();
            for mut session in &mut sessions {
                session.dirty = true;
            }
        }
        commands.entity(event.entity).try_despawn();
    }
}

fn on_load_snapshot_file(
    event: On<UiInput<InspectorLoadSnapshotFileRequest>>,
    mut catalog: ResMut<ExternalRuntimeCatalog>,
    mut sessions: Query<&mut InspectorSession>,
) {
    let page = event.event_target();
    let Ok(mut session) = sessions.get_mut(page) else {
        return;
    };
    let path = PathBuf::from(event.payload.path.trim());
    match InspectSocketIo::load_post_mortem(&path) {
        Ok(mut loaded) => {
            catalog.next_offline_id = catalog.next_offline_id.saturating_add(1);
            let runtime_id = format!("offline-{}:{}", catalog.next_offline_id, loaded.runtime.id);
            loaded.runtime.id = runtime_id.clone();
            catalog.offline.insert(runtime_id.clone(), loaded);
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
            session.dirty = true;
        }
        Err(error) => {
            session.status_error = Some(error);
            session.dirty = true;
        }
    }
}

fn sync_external_sessions(
    catalog: Res<ExternalRuntimeCatalog>,
    mut sessions: Query<(Entity, &mut InspectorSession)>,
    mut commands: Commands,
) {
    for (page, mut session) in &mut sessions {
        if let Some(offline) = catalog.offline.get(&session.active_runtime) {
            if !session.dirty {
                continue;
            }
            let view = OfflineSnapshotView(offline);
            session.graph = offline.graph.clone();
            session.trace = offline.trace.clone();
            session.world = view.world_page(&session);
            session.entity_detail = view.entity_detail(session.selected_entity);
            session.resource_detail = session.selected_resource.as_deref().and_then(|name| {
                offline
                    .snapshot
                    .resources
                    .iter()
                    .enumerate()
                    .find(|(_, r)| r.name == name || TypeName(&r.name).short() == name)
                    .map(|(i, e)| {
                        let meta = SnapshotValueMeta(&e.value_json);
                        ResourceDetail {
                            id: i as u64,
                            name: e.name.clone(),
                            short_name: TypeName(&e.name).short(),
                            reflected: meta.is_reflected(),
                            redacted: meta.is_redacted(),
                            size_bytes: e.value_json.len() as u64,
                            value_json: e.value_json.clone(),
                            source_file: None,
                        }
                    })
            });
            session.snapshots = vec![SnapshotSummary {
                id: offline.snapshot.id.clone(),
                label: offline.runtime.label.clone(),
                created_at_ms: 0,
                entity_count: offline.snapshot.entities.len() as u64,
                resource_count: offline.snapshot.resources.len() as u64,
                byte_size: offline.snapshot.byte_size,
                pinned: true,
                trace_sequence: offline.snapshot.trace_sequence,
            }];
            session.remote_refresh_needed = false;
            continue;
        }
        if !session.remote_refresh_needed {
            continue;
        }
        let Some((_, path)) = catalog.sockets.get(&session.active_runtime) else {
            continue;
        };
        session.remote_refresh_needed = false;
        let job = SocketQueryJob {
            path: path.clone(),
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
