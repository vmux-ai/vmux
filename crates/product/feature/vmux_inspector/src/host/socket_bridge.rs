use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_api::inspect::{
    ConnectionStatus, InspectRemoteRequest, InspectRemoteResponse, PostMortemSnapshot, RuntimeKind,
    RuntimeTargetRow, SnapshotSummary, WorldInspectQuery, WorldPage, WorldSummary,
};
use vmux_inspect::InspectWatchers;
use vmux_profile::ServicePaths;

use super::session::InspectorSession;
use crate::InspectorLoadSnapshotFileRequest;
use crate::driver::InspectSocketIo;

pub(super) struct SocketInspectPlugin;

impl Plugin for SocketInspectPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ExternalRuntimeCatalog>()
            .add_observer(on_load_snapshot_file)
            .add_systems(
                Update,
                (discover_local_sockets, sync_external_sessions).chain(),
            );
    }
}

#[derive(Resource, Default)]
pub(super) struct ExternalRuntimeCatalog {
    pub(super) sockets: BTreeMap<String, (RuntimeTargetRow, PathBuf)>,
    pub(super) offline: BTreeMap<String, PostMortemSnapshot>,
    probed: bool,
}

fn discover_local_sockets(
    watchers: Res<InspectWatchers>,
    mut catalog: ResMut<ExternalRuntimeCatalog>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if !watchers.is_active() {
        catalog.probed = false;
        return;
    }
    if catalog.probed {
        return;
    }
    catalog.probed = true;
    let dir = ServicePaths::inspect_sockets_dir();
    let discovered = InspectSocketIo::discover_live_sockets(&dir);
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
    if updated.keys().ne(catalog.sockets.keys()) {
        catalog.sockets = updated;
        for mut session in &mut sessions {
            session.dirty = true;
        }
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
        Ok(loaded) => {
            let runtime_id = loaded.runtime.id.clone();
            catalog.offline.insert(runtime_id.clone(), loaded);
            session.active_runtime = runtime_id;
            session.runtime_generation = session.runtime_generation.wrapping_add(1);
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
    mut sessions: Query<&mut InspectorSession>,
) {
    for mut session in &mut sessions {
        if !session.dirty {
            continue;
        }
        if let Some(offline) = catalog.offline.get(&session.active_runtime) {
            session.graph = offline.graph.clone();
            session.trace = offline.trace.clone();
            session.world = WorldPage {
                summary: WorldSummary {
                    entity_count: offline.snapshot.entities.len() as u64,
                    resource_count: offline.snapshot.resources.len() as u64,
                    ..Default::default()
                },
                entities: offline
                    .snapshot
                    .entities
                    .iter()
                    .map(|entry| entry.summary.clone())
                    .collect(),
                total_matching: offline.snapshot.entities.len() as u64,
                offset: 0,
                limit: 250,
                ..Default::default()
            };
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
            continue;
        }
        let Some((_, path)) = catalog.sockets.get(&session.active_runtime) else {
            continue;
        };
        if let Ok(InspectRemoteResponse::Graph(graph)) =
            InspectSocketIo::query_socket(path, &InspectRemoteRequest::Graph)
        {
            session.graph = graph;
        }
        let world_query = WorldInspectQuery {
            search: session.search.clone(),
            component_filter: (!session.component_filter.is_empty())
                .then(|| session.component_filter.clone()),
            plugin_owner: (!session.plugin_owner.is_empty()).then(|| session.plugin_owner.clone()),
            offset: session.offset,
            limit: 100,
        };
        match InspectSocketIo::query_socket(path, &InspectRemoteRequest::World(world_query)) {
            Ok(InspectRemoteResponse::World(world)) => session.world = world,
            Err(error) => session.status_error = Some(error),
            _ => {}
        }
    }
}
