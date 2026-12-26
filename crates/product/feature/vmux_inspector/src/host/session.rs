use bevy_app::prelude::{App, Last, Plugin, Update};
use bevy_ecs::prelude::{
    Add, Changed, Commands, Component, Entity, EntityEvent, Has, IntoScheduleConfigs, On,
    Populated, Query, Remove,
};
use bevy_ecs::system::SystemParam;
use vmux_api::inspect::{
    EcsSection, EntityDetail, InspectorEffect, InspectorEffectKind, InspectorView, MutationRecord,
    PluginGraphSnapshot, ResourceDetail, SnapshotDiff, SnapshotSummary, TraceBoundary, TracePage,
    TraceQuery, WorldInspectQuery, WorldPage,
};
use vmux_ecs::{
    PageMetadata, UiEvent, UiIpcSet, UiState, UiStateEmitSet, UiStatePlugin, UiStateWrite,
    UnixMillis,
};
use vmux_inspect::{InspectProbeSet, InspectProjection, InspectSubscription, InspectWatchers};

use super::service_bridge::{ServiceProbeState, ServiceRuntime};
use super::socket_bridge::{RuntimeTarget, SocketDiscoveryConfig};
use crate::{
    DebugRoute, InspectorEntitiesLoadMoreRequest, InspectorFilterRequest, InspectorRefreshRequest,
    InspectorSelectEntityRequest, InspectorSelectPluginRequest, InspectorSelectResourceRequest,
    InspectorSelectRuntimeRequest, InspectorSelectSectionRequest, InspectorSelectViewRequest,
    InspectorToggleSidebarRequest, InspectorUiState,
};

pub(super) struct SessionPlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiStatePlugin::<InspectorUiState>::default())
            .add_observer(on_add)
            .add_observer(on_remove)
            .add_observer(on_select_view)
            .add_observer(on_select_section)
            .add_observer(on_select_runtime)
            .add_observer(on_filter)
            .add_observer(on_entities_load_more)
            .add_observer(on_select_node)
            .add_observer(on_select_entity)
            .add_observer(on_select_resource)
            .add_observer(on_refresh)
            .add_observer(on_toggle_sidebar)
            .add_systems(Update, sync_url.after(UiIpcSet::Dispatch))
            .add_systems(Last, sync_subscriptions.before(InspectProbeSet::Collect))
            .add_systems(
                Last,
                publish_projections
                    .after(InspectProbeSet::Finish)
                    .before(UiStateEmitSet),
            );
    }
}

#[derive(Component, Default)]
#[require(UiState<InspectorUiState>, InspectSubscription, InspectProjection)]
pub(crate) struct InspectorSession {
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

#[derive(SystemParam)]
pub(crate) struct InspectorSessions<'w, 's> {
    pub(crate) service_probe: Query<'w, 's, &'static mut ServiceProbeState>,
    pub(crate) socket_config: Query<'w, 's, &'static mut SocketDiscoveryConfig>,
    pub(crate) targets: Query<'w, 's, &'static RuntimeTarget>,
    pub(crate) sessions: Query<'w, 's, &'static mut InspectorSession>,
}

impl InspectorSessions<'_, '_> {
    pub(crate) fn set_effect(
        session: &mut InspectorSession,
        kind: InspectorEffectKind,
        message: impl Into<String>,
    ) {
        session.effect = InspectorEffect {
            revision: session.effect.revision.wrapping_add(1),
            kind,
            message: message.into(),
        };
        session.dirty = true;
    }

    pub(crate) fn is_external(&self, session: &InspectorSession) -> bool {
        !session.active_runtime.is_empty()
            && self
                .targets
                .iter()
                .any(|target| target.0.id == session.active_runtime)
    }
}

fn on_add(
    event: On<Add<InspectorSession>>,
    mut watchers: Query<&mut InspectWatchers>,
    mut sessions: Query<(&mut InspectorSession, Option<&PageMetadata>)>,
) {
    if let Ok(mut watchers) = watchers.single_mut() {
        watchers.count = watchers.count.saturating_add(1);
    }
    if let Ok((mut session, metadata)) = sessions.get_mut(event.event_target()) {
        if let Some(metadata) = metadata {
            session.view = DebugRoute::from_url(&metadata.url).view;
        }
        session.dirty = true;
    }
}

fn on_remove(_event: On<Remove<InspectorSession>>, mut watchers: Query<&mut InspectWatchers>) {
    if let Ok(mut watchers) = watchers.single_mut() {
        watchers.count = watchers.count.saturating_sub(1);
    }
}

fn on_select_view(
    event: On<UiEvent<InspectorSelectViewRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.view = event.payload.view;
        session.dirty = true;
    }
}

fn on_select_section(
    event: On<UiEvent<InspectorSelectSectionRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.section = event.payload.section;
        session.dirty = true;
    }
}

fn on_select_runtime(
    event: On<UiEvent<InspectorSelectRuntimeRequest>>,
    mut sessions: InspectorSessions,
) {
    let is_external = sessions
        .targets
        .iter()
        .any(|target| target.0.id == event.payload.runtime_id);
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.active_runtime = event.payload.runtime_id.clone();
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

fn on_filter(event: On<UiEvent<InspectorFilterRequest>>, mut sessions: InspectorSessions) {
    let is_external = sessions
        .sessions
        .get(event.event_target())
        .is_ok_and(|session| sessions.is_external(session));
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.search = event.payload.search.clone();
        session.component_filter = event.payload.component_filter.clone();
        session.plugin_owner = event.payload.plugin_owner.clone();
        session.offset = event.payload.offset;
        session.entity_limit = 100;
        session.entities_loading_more = false;
        session.remote_refresh_needed = is_external;
        session.dirty = true;
    }
}

fn on_entities_load_more(
    event: On<UiEvent<InspectorEntitiesLoadMoreRequest>>,
    mut sessions: InspectorSessions,
) {
    let is_external = sessions
        .sessions
        .get(event.event_target())
        .is_ok_and(|session| sessions.is_external(session));
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        let current_limit = session.entity_limit.clamp(100, 250);
        let loaded = u64::from(session.offset).saturating_add(session.world.entities.len() as u64);
        if session.entities_loading_more
            || current_limit >= 250
            || loaded >= session.world.total_matching
        {
            return;
        }
        session.entity_limit = current_limit.saturating_add(100).min(250);
        session.entities_loading_more = true;
        session.remote_refresh_needed = is_external;
        session.dirty = true;
    }
}

fn on_select_node(
    event: On<UiEvent<InspectorSelectPluginRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.selected_plugin = event.payload.plugin_id.clone();
        session.dirty = true;
    }
}

fn on_select_entity(
    event: On<UiEvent<InspectorSelectEntityRequest>>,
    mut sessions: InspectorSessions,
) {
    let is_external = sessions
        .sessions
        .get(event.event_target())
        .is_ok_and(|session| sessions.is_external(session));
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.selected_entity = event.payload.entity;
        session.selected_resource = None;
        session.resource_detail = None;
        session.remote_refresh_needed = is_external;
        session.dirty = true;
    }
}

fn on_select_resource(
    event: On<UiEvent<InspectorSelectResourceRequest>>,
    mut sessions: InspectorSessions,
) {
    let is_external = sessions
        .sessions
        .get(event.event_target())
        .is_ok_and(|session| sessions.is_external(session));
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.selected_resource = event.payload.resource_name.clone();
        session.selected_entity = None;
        session.entity_detail = None;
        session.remote_refresh_needed = is_external;
        session.dirty = true;
    }
}

fn on_refresh(event: On<UiEvent<InspectorRefreshRequest>>, mut sessions: InspectorSessions) {
    if let Ok(mut probe) = sessions.service_probe.single_mut() {
        probe.probed = false;
    }
    if let Ok(mut config) = sessions.socket_config.single_mut() {
        config.probed = false;
    }
    let is_external = sessions
        .sessions
        .get(event.event_target())
        .is_ok_and(|session| sessions.is_external(session));
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.status_error = None;
        session.remote_refresh_needed = is_external;
        session.dirty = true;
    }
}

fn on_toggle_sidebar(
    event: On<UiEvent<InspectorToggleSidebarRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.sidebar_collapsed = !event.payload.open;
        session.dirty = true;
    }
}

fn sync_url(
    mut sessions: Populated<(&PageMetadata, &mut InspectorSession), Changed<PageMetadata>>,
) {
    for (metadata, mut session) in &mut sessions {
        let view = DebugRoute::from_url(&metadata.url).view;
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
    mut query: Populated<(&InspectorSession, &mut InspectSubscription)>,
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
        Entity,
        &mut InspectorSession,
        &InspectProjection,
        Option<&PageMetadata>,
    )>,
    mut commands: Commands,
) {
    let now_ms = UnixMillis::now().0;
    for (page, mut session, projection, metadata) in &mut sessions {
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
        let url = metadata
            .map(|meta| meta.url.clone())
            .unwrap_or_else(|| DebugRoute { view: session.view }.url().to_string());
        let state = InspectorUiState::from((&*session, url.as_str(), runtimes, non_local));
        commands.trigger(UiStateWrite::<InspectorUiState>::from_event(page, &state));
    }
}
