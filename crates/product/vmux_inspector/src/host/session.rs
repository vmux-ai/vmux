use bevy_app::prelude::{App, Last, Plugin, Update};
use bevy_ecs::prelude::{
    Add, Changed, Component, EntityEvent, Has, IntoScheduleConfigs, On, Populated,
    PopulatedMessageReader, Query, Remove,
};
use vmux_api::inspect::{
    EcsSection, EntityDetail, InspectorEffect, InspectorView, MutationRecord, PluginGraphSnapshot,
    ResourceDetail, SnapshotDiff, SnapshotSummary, TraceBoundary, TracePage, TraceQuery,
    WorldInspectQuery, WorldPage,
};
use vmux_ecs::{FrameSet, PageMetadata, UnixMillis};
use vmux_inspect::{InspectProbeSet, Projection, Subscription, Watchers};

use super::InspectorStage;
use super::service_bridge::{ServiceProbeState, ServiceRuntime};
use super::socket_bridge::{RuntimeTarget, SocketDiscoveryConfig};
use crate::{
    EntitiesLoadMoreRequest, FilterRequest, RefreshRequest, RouteView, SelectEntityRequest,
    SelectPluginRequest, SelectResourceRequest, SelectRuntimeRequest, SelectSectionRequest,
    SelectViewRequest, Snapshot, ToggleSidebarRequest,
};

pub(super) struct SessionPlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_add)
            .add_observer(on_remove)
            .add_systems(
                Update,
                (
                    select_view,
                    select_section,
                    select_runtime,
                    filter,
                    load_more_entities,
                    select_node,
                    select_entity,
                    select_resource,
                    refresh,
                    toggle_sidebar,
                )
                    .in_set(InspectorStage::Handle),
            )
            .add_systems(Update, sync_url.in_set(InspectorStage::Sync))
            .add_systems(Last, sync_subscriptions.before(InspectProbeSet::Collect))
            .add_systems(
                Last,
                publish_projections
                    .after(InspectProbeSet::Finish)
                    .before(FrameSet::Project),
            );
    }
}

#[derive(Component, Default)]
#[require(Snapshot, Subscription, Projection)]
pub struct Session {
    pub(crate) active_runtime: String,
    pub(crate) runtime_generation: u64,
    pub(crate) remote_refresh_needed: bool,
    pub(crate) view: InspectorView,
    pub(crate) section: EcsSection,
    pub(crate) search: String,
    pub(crate) component_filter: String,
    pub(crate) plugin_owner: String,
    pub(crate) offset: u32,
    pub(crate) entity_limit: u32,
    pub(crate) entities_loading_more: bool,
    pub(crate) selected_plugin: Option<String>,
    pub(crate) selected_entity: Option<u64>,
    pub(crate) selected_resource: Option<String>,
    pub(crate) compare_before: Option<String>,
    pub(crate) compare_after: Option<String>,
    pub(crate) compare_live: bool,
    pub(crate) graph: PluginGraphSnapshot,
    pub(crate) world: WorldPage,
    pub(crate) entity_detail: Option<EntityDetail>,
    pub(crate) resource_detail: Option<ResourceDetail>,
    pub(crate) snapshots: Vec<SnapshotSummary>,
    pub(crate) diff: Option<SnapshotDiff>,
    pub(crate) diff_pending: bool,
    pub(crate) diff_generation: u64,
    pub(crate) trace: TracePage,
    pub(crate) trace_limit: u32,
    pub(crate) trace_loading_more: bool,
    pub(crate) trace_boundary: Option<TraceBoundary>,
    pub(crate) trace_search: String,
    pub(crate) trace_entity: Option<u64>,
    pub(crate) trace_from_seq: Option<u64>,
    pub(crate) trace_to_seq: Option<u64>,
    pub(crate) selected_trace_seq: Option<u64>,
    pub(crate) sidebar_collapsed: bool,
    pub(crate) trace_stream_mode: bool,
    pub(crate) trace_stream_unfollow: bool,
    pub(crate) trace_stream_level_mask: u8,
    pub(crate) mutation_unlocked: bool,
    pub(crate) mutations: Vec<MutationRecord>,
    pub(crate) status_error: Option<String>,
    pub(crate) last_updated_ms: i64,
    pub(crate) effect: InspectorEffect,
    pub(crate) dirty: bool,
    pub(crate) last_projected_revision: u64,
}

fn on_add(
    event: On<Add<Session>>,
    mut watchers: Query<&mut Watchers>,
    mut sessions: Query<(&mut Session, Option<&PageMetadata>)>,
) {
    if let Ok(mut watchers) = watchers.single_mut() {
        watchers.count = watchers.count.saturating_add(1);
    }
    if let Ok((mut session, metadata)) = sessions.get_mut(event.event_target()) {
        if let Some(metadata) = metadata {
            session.view = RouteView::from(metadata.url.as_str()).0;
        }
        session.dirty = true;
    }
}

fn on_remove(_event: On<Remove<Session>>, mut watchers: Query<&mut Watchers>) {
    if let Ok(mut watchers) = watchers.single_mut() {
        watchers.count = watchers.count.saturating_sub(1);
    }
}

fn select_view(
    mut requests: PopulatedMessageReader<SelectViewRequest>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            session.view = request.view;
            session.dirty = true;
        }
    }
}

fn select_section(
    mut requests: PopulatedMessageReader<SelectSectionRequest>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            session.section = request.section;
            session.dirty = true;
        }
    }
}

fn select_runtime(
    mut requests: PopulatedMessageReader<SelectRuntimeRequest>,
    targets: Query<&RuntimeTarget>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        let is_external = targets
            .iter()
            .any(|target| target.0.id == request.runtime_id);
        if let Ok(mut session) = sessions.get_mut(request.target) {
            session.active_runtime = request.runtime_id.clone();
            session.runtime_generation = session.runtime_generation.wrapping_add(1);
            session.offset = 0;
            session.entity_limit = 100;
            session.entities_loading_more = false;
            session.trace_limit = 200;
            session.trace_loading_more = false;
            session.selected_plugin = None;
            session.selected_entity = None;
            session.selected_resource = None;
            session.entity_detail = None;
            session.resource_detail = None;
            session.selected_trace_seq = None;
            session.graph = Default::default();
            session.world = Default::default();
            session.trace = Default::default();
            session.snapshots.clear();
            session.mutations.clear();
            session.diff = None;
            session.diff_pending = false;
            session.compare_before = None;
            session.compare_after = None;
            session.compare_live = false;
            session.status_error = None;
            session.remote_refresh_needed = is_external;
            session.dirty = true;
        }
    }
}

fn filter(
    mut requests: PopulatedMessageReader<FilterRequest>,
    targets: Query<&RuntimeTarget>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            let is_external = !session.active_runtime.is_empty()
                && targets
                    .iter()
                    .any(|target| target.0.id == session.active_runtime);
            session.search = request.search.clone();
            session.component_filter = request.component_filter.clone();
            session.plugin_owner = request.plugin_owner.clone();
            session.offset = request.offset;
            session.entity_limit = 100;
            session.entities_loading_more = false;
            session.remote_refresh_needed = is_external;
            session.dirty = true;
        }
    }
}

fn load_more_entities(
    mut requests: PopulatedMessageReader<EntitiesLoadMoreRequest>,
    targets: Query<&RuntimeTarget>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            let is_external = !session.active_runtime.is_empty()
                && targets
                    .iter()
                    .any(|target| target.0.id == session.active_runtime);
            let current_limit = session.entity_limit.clamp(100, 250);
            let loaded =
                u64::from(session.offset).saturating_add(session.world.entities.len() as u64);
            if session.entities_loading_more
                || current_limit >= 250
                || loaded >= session.world.total_matching
            {
                continue;
            }
            session.entity_limit = current_limit.saturating_add(100).min(250);
            session.entities_loading_more = true;
            session.remote_refresh_needed = is_external;
            session.dirty = true;
        }
    }
}

fn select_node(
    mut requests: PopulatedMessageReader<SelectPluginRequest>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            session.selected_plugin = request.plugin_id.clone();
            session.dirty = true;
        }
    }
}

fn select_entity(
    mut requests: PopulatedMessageReader<SelectEntityRequest>,
    targets: Query<&RuntimeTarget>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            let is_external = !session.active_runtime.is_empty()
                && targets
                    .iter()
                    .any(|target| target.0.id == session.active_runtime);
            session.selected_entity = request.entity;
            session.selected_resource = None;
            session.resource_detail = None;
            session.remote_refresh_needed = is_external;
            session.dirty = true;
        }
    }
}

fn select_resource(
    mut requests: PopulatedMessageReader<SelectResourceRequest>,
    targets: Query<&RuntimeTarget>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            let is_external = !session.active_runtime.is_empty()
                && targets
                    .iter()
                    .any(|target| target.0.id == session.active_runtime);
            session.selected_resource = request.resource_name.clone();
            session.selected_entity = None;
            session.entity_detail = None;
            session.remote_refresh_needed = is_external;
            session.dirty = true;
        }
    }
}

fn refresh(
    mut requests: PopulatedMessageReader<RefreshRequest>,
    mut service_probe: Query<&mut ServiceProbeState>,
    mut socket_config: Query<&mut SocketDiscoveryConfig>,
    targets: Query<&RuntimeTarget>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut probe) = service_probe.single_mut() {
            probe.probed = false;
        }
        if let Ok(mut config) = socket_config.single_mut() {
            config.probed = false;
        }
        if let Ok(mut session) = sessions.get_mut(request.target) {
            let is_external = !session.active_runtime.is_empty()
                && targets
                    .iter()
                    .any(|target| target.0.id == session.active_runtime);
            session.status_error = None;
            session.remote_refresh_needed = is_external;
            session.dirty = true;
        }
    }
}

fn toggle_sidebar(
    mut requests: PopulatedMessageReader<ToggleSidebarRequest>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            session.sidebar_collapsed = !request.open;
            session.dirty = true;
        }
    }
}

fn sync_url(mut sessions: Populated<(&PageMetadata, &mut Session), Changed<PageMetadata>>) {
    for (metadata, mut session) in &mut sessions {
        let view = RouteView::from(metadata.url.as_str()).0;
        let query_component = metadata
            .url
            .split_once('?')
            .and_then(|(_, query)| {
                query
                    .split('#')
                    .next()
                    .unwrap_or(query)
                    .split('&')
                    .find_map(|pair| pair.strip_prefix("component="))
            })
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if session.view != view
            || query_component
                .as_deref()
                .is_some_and(|comp| session.component_filter != comp)
        {
            session.view = view;
            if let Some(comp) = query_component {
                session.component_filter = comp;
                session.selected_entity = None;
            }
            session.dirty = true;
        }
    }
}

fn sync_subscriptions(
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut query: Populated<(&Session, &mut Subscription)>,
) {
    for (session, mut sub) in &mut query {
        let is_external = !session.active_runtime.is_empty()
            && (targets.iter().any(|t| t.0.id == session.active_runtime)
                || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)));
        if !session.dirty || is_external {
            continue;
        }
        sub.query = WorldInspectQuery {
            search: session.search.clone(),
            component_filter: (!session.component_filter.is_empty())
                .then(|| session.component_filter.clone()),
            plugin_owner: (!session.plugin_owner.is_empty()).then(|| session.plugin_owner.clone()),
            offset: session.offset,
            limit: session.entity_limit.clamp(100, 250),
        };
        sub.trace_query = TraceQuery {
            boundary: session.trace_boundary,
            search: session.trace_search.clone(),
            entity: session.trace_entity,
            from_seq: session.trace_from_seq,
            to_seq: session.trace_to_seq,
            limit: session.trace_limit.clamp(200, 500),
        };
        sub.selected_entity = session.selected_entity;
        sub.selected_resource = session.selected_resource.clone();
        sub.dirty = true;
    }
}

fn publish_projections(
    targets: Query<(&RuntimeTarget, Has<ServiceRuntime>)>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sessions: Populated<(
        &mut Session,
        &mut Snapshot,
        &Projection,
        Option<&PageMetadata>,
    )>,
) {
    let now_ms = UnixMillis::now().0;
    for (mut session, mut snapshot, projection, metadata) in &mut sessions {
        let non_local = !session.active_runtime.is_empty()
            && (targets
                .iter()
                .any(|(t, _)| t.0.id == session.active_runtime)
                || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)));
        if !session.dirty && (non_local || session.last_projected_revision == projection.revision) {
            continue;
        }
        if !non_local {
            session.graph = projection.graph.clone();
            session.world = projection.world.clone();
            session.trace = projection.trace.clone();
            session.entity_detail = projection.entity_detail.clone();
            session.resource_detail = projection.resource_detail.clone();
            session.snapshots = projection.snapshots.clone();
            session.last_projected_revision = projection.revision;
        }
        session.entities_loading_more = false;
        session.trace_loading_more = false;
        session.last_updated_ms = now_ms;
        session.dirty = false;
        if !non_local
            && session.view == InspectorView::Ecs
            && session.selected_entity.is_none()
            && session.selected_resource.is_none()
            && let Some(first) = session
                .world
                .entities
                .iter()
                .find(|entity| {
                    !entity.name.is_empty()
                        && !entity.name.starts_with("Entity(")
                        && entity.components.iter().any(|c| {
                            matches!(c.as_str(), "Space" | "PageMetadata" | "Tab" | "Stack")
                        })
                })
                .or_else(|| {
                    session.world.entities.iter().find(|entity| {
                        !entity.name.is_empty() && !entity.name.starts_with("Entity(")
                    })
                })
                .or_else(|| session.world.entities.first())
        {
            session.selected_entity = Some(first.entity);
            session.dirty = true;
        }
        let mut runtimes = projection.runtimes.clone();
        let mut service_rows = Vec::new();
        let mut other_rows = Vec::new();
        for (target, is_service) in &targets {
            if is_service {
                service_rows.push(target.0.clone());
            } else {
                other_rows.push(target.0.clone());
            }
        }
        other_rows.sort_by(|left, right| left.id.cmp(&right.id));
        service_rows.extend(other_rows);
        for row in service_rows {
            if !runtimes.iter().any(|existing| existing.id == row.id) {
                runtimes.push(row);
            }
        }
        let route_url = metadata.map(|meta| meta.url.as_str());
        let next = Snapshot::from((&*session, route_url, runtimes, non_local));
        if *snapshot != next {
            *snapshot = next;
        }
    }
}
