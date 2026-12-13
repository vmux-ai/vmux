use bevy_app::prelude::{App, Last, Plugin, Update};
use bevy_ecs::prelude::{
    Add, Changed, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, On, Query, Remove,
    ResMut,
};
use bevy_ecs::system::SystemParam;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::inspect::{
    EcsSection, EntityDetail, InspectorEffect, InspectorEffectKind, InspectorView, MutationRecord,
    PluginGraphSnapshot, ResourceDetail, RuntimeTargetRow, SnapshotDiff, SnapshotSummary,
    TraceBoundary, TracePage, TraceQuery, WorldInspectQuery, WorldPage,
};
use vmux_ecs::{
    PageMetadata, UiEvent, UiIpcSet, UiState, UiStateEmitSet, UiStatePlugin, UiStateWrite,
    UnixMillis,
};
use vmux_inspect::{
    InspectProbeSet, InspectProjection, InspectSubscription, InspectWatchers,
    MUTATION_BUILD_ENABLED,
};

use super::service_bridge::{RuntimeScope, ServiceRuntimeCatalog};
use super::socket_bridge::ExternalRuntimeCatalog;
use crate::{
    DebugRoute, InspectorFilterRequest, InspectorRefreshRequest, InspectorSelectEntityRequest,
    InspectorSelectPluginRequest, InspectorSelectResourceRequest, InspectorSelectRuntimeRequest,
    InspectorSelectSectionRequest, InspectorSelectViewRequest, InspectorUiState,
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
            .add_observer(on_select_node)
            .add_observer(on_select_entity)
            .add_observer(on_select_resource)
            .add_observer(on_refresh)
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
    pub(crate) trace_boundary: Option<TraceBoundary>,
    pub(crate) trace_search: String,
    pub(crate) trace_entity: Option<u64>,
    pub(crate) trace_from_seq: Option<u64>,
    pub(crate) trace_to_seq: Option<u64>,
    pub(crate) selected_trace_seq: Option<u64>,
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
    pub(crate) service: ResMut<'w, ServiceRuntimeCatalog>,
    pub(crate) external: ResMut<'w, ExternalRuntimeCatalog>,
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

    pub(crate) fn is_remote(session: &InspectorSession, catalog: &ServiceRuntimeCatalog) -> bool {
        catalog.target.as_ref().is_some_and(|row| {
            !session.active_runtime.is_empty() && row.id == session.active_runtime
        })
    }

    pub(crate) fn is_external(
        session: &InspectorSession,
        service: &ServiceRuntimeCatalog,
        external: &ExternalRuntimeCatalog,
    ) -> bool {
        Self::is_remote(session, service)
            || external.sockets.contains_key(&session.active_runtime)
            || external.offline.contains_key(&session.active_runtime)
    }
}

impl From<(&InspectorSession, &str, Vec<RuntimeTargetRow>, bool)> for InspectorUiState {
    fn from(
        (session, url, runtimes, non_local): (&InspectorSession, &str, Vec<RuntimeTargetRow>, bool),
    ) -> Self {
        let options = [
            InspectorView::Plugins,
            InspectorView::Ecs,
            InspectorView::Timeline,
            InspectorView::Snapshots,
        ]
        .into_iter()
        .map(|view| {
            let route = DebugRoute { view };
            AddressOption {
                label_key: route.title_key().into(),
                intent: Some(AddressIntent::Navigate {
                    url: route.url().into(),
                }),
                ..Default::default()
            }
        })
        .collect();
        let current_route = DebugRoute { view: session.view };
        let address = PageAddress {
            url: url.to_string(),
            current: AddressOption {
                label_key: "inspector-title".into(),
                icon: Some(vmux_api::BuiltinIcon::Activity),
                intent: Some(AddressIntent::Navigate {
                    url: "vmux://debug/".into(),
                }),
                ..Default::default()
            },
            fixed: vec![AddressCrumb {
                entry: AddressOption {
                    label_key: current_route.title_key().into(),
                    intent: Some(AddressIntent::Navigate {
                        url: current_route.url().into(),
                    }),
                    ..Default::default()
                },
                options,
                active: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let active_runtime = if session.active_runtime.is_empty() {
            runtimes
                .first()
                .map(|row| row.id.clone())
                .unwrap_or_default()
        } else {
            session.active_runtime.clone()
        };
        Self {
            address,
            runtimes,
            active_runtime,
            view: session.view,
            section: session.section,
            search: session.search.clone(),
            component_filter: session.component_filter.clone(),
            plugin_owner: session.plugin_owner.clone(),
            selected_plugin: session.selected_plugin.clone(),
            selected_entity: session.selected_entity,
            selected_resource: session.selected_resource.clone(),
            compare_before: session.compare_before.clone(),
            compare_after: session.compare_after.clone(),
            compare_live: session.compare_live,
            graph: session.graph.clone(),
            world: session.world.clone(),
            entity_detail: session.entity_detail.clone(),
            resource_detail: session.resource_detail.clone(),
            snapshots: session.snapshots.clone(),
            diff: session.diff.clone(),
            diff_pending: session.diff_pending,
            trace: session.trace.clone(),
            trace_boundary: session.trace_boundary,
            trace_search: session.trace_search.clone(),
            trace_entity: session.trace_entity,
            trace_from_seq: session.trace_from_seq,
            trace_to_seq: session.trace_to_seq,
            selected_trace_seq: session.selected_trace_seq,
            mutation_build_enabled: MUTATION_BUILD_ENABLED,
            mutation_unlocked: MUTATION_BUILD_ENABLED && session.mutation_unlocked && !non_local,
            mutations: session.mutations.clone(),
            status_error: session.status_error.clone(),
            last_updated_ms: session.last_updated_ms,
            effect: session.effect.clone(),
        }
    }
}

fn on_add(
    event: On<Add<InspectorSession>>,
    mut watchers: ResMut<InspectWatchers>,
    mut sessions: Query<(&mut InspectorSession, Option<&PageMetadata>)>,
) {
    watchers.count = watchers.count.saturating_add(1);
    if let Ok((mut session, metadata)) = sessions.get_mut(event.event_target()) {
        if let Some(metadata) = metadata {
            session.view = DebugRoute::from_url(&metadata.url).view;
        }
        session.dirty = true;
    }
}

fn on_remove(_event: On<Remove<InspectorSession>>, mut watchers: ResMut<InspectWatchers>) {
    watchers.count = watchers.count.saturating_sub(1);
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
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.active_runtime = event.payload.runtime_id.clone();
        session.runtime_generation = session.runtime_generation.wrapping_add(1);
        session.offset = 0;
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
        session.remote_refresh_needed =
            InspectorSessions::is_external(&session, &sessions.service, &sessions.external);
        session.dirty = true;
    }
}

fn on_filter(event: On<UiEvent<InspectorFilterRequest>>, mut sessions: InspectorSessions) {
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.search = event.payload.search.clone();
        session.component_filter = event.payload.component_filter.clone();
        session.plugin_owner = event.payload.plugin_owner.clone();
        session.offset = event.payload.offset;
        session.remote_refresh_needed =
            InspectorSessions::is_external(&session, &sessions.service, &sessions.external);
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
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.selected_entity = event.payload.entity;
        session.selected_resource = None;
        session.resource_detail = None;
        session.remote_refresh_needed =
            InspectorSessions::is_external(&session, &sessions.service, &sessions.external);
        session.dirty = true;
    }
}

fn on_select_resource(
    event: On<UiEvent<InspectorSelectResourceRequest>>,
    mut sessions: InspectorSessions,
) {
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.selected_resource = event.payload.resource_name.clone();
        session.selected_entity = None;
        session.entity_detail = None;
        session.remote_refresh_needed =
            InspectorSessions::is_external(&session, &sessions.service, &sessions.external);
        session.dirty = true;
    }
}

fn on_refresh(event: On<UiEvent<InspectorRefreshRequest>>, mut sessions: InspectorSessions) {
    sessions.service.probed = false;
    sessions.external.probed = false;
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.status_error = None;
        session.remote_refresh_needed =
            InspectorSessions::is_external(&session, &sessions.service, &sessions.external);
        session.dirty = true;
    }
}

fn sync_url(mut sessions: Query<(&PageMetadata, &mut InspectorSession), Changed<PageMetadata>>) {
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
    scope: RuntimeScope,
    mut query: Query<(&InspectorSession, &mut InspectSubscription)>,
) {
    for (session, mut sub) in &mut query {
        if !session.dirty || scope.is_external(session) {
            continue;
        }
        sub.query = WorldInspectQuery {
            search: session.search.clone(),
            component_filter: (!session.component_filter.is_empty())
                .then(|| session.component_filter.clone()),
            plugin_owner: (!session.plugin_owner.is_empty()).then(|| session.plugin_owner.clone()),
            offset: session.offset,
            limit: 100,
        };
        sub.trace_query = TraceQuery {
            boundary: session.trace_boundary,
            search: session.trace_search.clone(),
            entity: session.trace_entity,
            from_seq: session.trace_from_seq,
            to_seq: session.trace_to_seq,
            limit: 200,
        };
        sub.selected_entity = session.selected_entity;
        sub.selected_resource = session.selected_resource.clone();
        sub.dirty = true;
    }
}

fn publish_projections(
    scope: RuntimeScope,
    mut sessions: Query<(
        Entity,
        &mut InspectorSession,
        &InspectProjection,
        Option<&PageMetadata>,
    )>,
    mut commands: Commands,
) {
    let now_ms = UnixMillis::now().0;
    for (page, mut session, projection, metadata) in &mut sessions {
        let non_local = scope.is_external(&session);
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
        if let Some(service) = &scope.service.target
            && !runtimes.iter().any(|row| row.id == service.id)
        {
            runtimes.push(service.clone());
        }
        for (row, _) in scope.external.sockets.values() {
            if !runtimes.iter().any(|existing| existing.id == row.id) {
                runtimes.push(row.clone());
            }
        }
        for offline in scope.external.offline.values() {
            if !runtimes
                .iter()
                .any(|existing| existing.id == offline.runtime.id)
            {
                runtimes.push(offline.runtime.clone());
            }
        }
        let url = metadata
            .map(|meta| meta.url.clone())
            .unwrap_or_else(|| DebugRoute { view: session.view }.url().to_string());
        let state = InspectorUiState::from((&*session, url.as_str(), runtimes, non_local));
        commands.trigger(UiStateWrite::<InspectorUiState>::from_event(page, &state));
    }
}
