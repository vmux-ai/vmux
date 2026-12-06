use bevy::ecs::system::SystemParam;
use bevy::prelude::{
    Add, App, Changed, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, Last,
    MessageWriter, On, Plugin, Query, Remove, Res, ResMut, Update,
};
use bevy_cef::prelude::UiInput;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::inspect::{
    EcsSection, EntityDetail, InspectorEffect, InspectorEffectKind, InspectorView, MutationRecord,
    PluginGraphSnapshot, ResourceDetail, RuntimeTargetRow, SnapshotDiff, SnapshotSummary,
    TraceBoundary, TracePage, TraceQuery, WorldInspectQuery, WorldPage,
};
use vmux_ecs::{PageMetadata, UiState, UiStateEmitSet, UiStatePlugin, UiStateWrite, UnixMillis};
use vmux_inspect::{
    InspectProbeSet, InspectProjection, InspectSubscription, InspectTraceControlRequest,
    InspectWatchers, mutation_build_enabled,
};

use super::service_bridge::{ServiceInspectControlRequest, ServiceRuntimeCatalog};
use super::socket_bridge::ExternalRuntimeCatalog;
use crate::{
    DebugRoute, InspectorFilterRequest, InspectorRefreshRequest, InspectorSelectEntityRequest,
    InspectorSelectPluginRequest, InspectorSelectResourceRequest, InspectorSelectRuntimeRequest,
    InspectorSelectSectionRequest, InspectorSelectTraceRequest, InspectorSelectViewRequest,
    InspectorTraceClearRequest, InspectorTraceFilterRequest, InspectorTraceToggleRequest,
    InspectorUiState,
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
            .add_observer(on_trace_toggle)
            .add_observer(on_trace_clear)
            .add_observer(on_trace_filter)
            .add_observer(on_select_trace)
            .add_systems(
                Update,
                sync_url.after(bevy_cef::prelude::UiEventSystems::Flush),
            )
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
    pub(crate) catalog: Res<'w, ServiceRuntimeCatalog>,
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

impl From<(&InspectorSession, &str, Vec<RuntimeTargetRow>)> for InspectorUiState {
    fn from((session, url, runtimes): (&InspectorSession, &str, Vec<RuntimeTargetRow>)) -> Self {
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
            mutation_build_enabled: mutation_build_enabled(),
            mutation_unlocked: mutation_build_enabled() && session.mutation_unlocked,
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
    watchers.attach();
    if let Ok((mut session, metadata)) = sessions.get_mut(event.event_target()) {
        if let Some(metadata) = metadata {
            session.view = DebugRoute::from_url(&metadata.url).view;
        }
        session.dirty = true;
    }
}

fn on_remove(_event: On<Remove<InspectorSession>>, mut watchers: ResMut<InspectWatchers>) {
    watchers.detach();
}

fn on_select_view(
    event: On<UiInput<InspectorSelectViewRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.view = event.payload.view;
        session.dirty = true;
    }
}

fn on_select_section(
    event: On<UiInput<InspectorSelectSectionRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.section = event.payload.section;
        session.dirty = true;
    }
}

fn on_select_runtime(
    event: On<UiInput<InspectorSelectRuntimeRequest>>,
    mut sessions: InspectorSessions,
) {
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.active_runtime = event.payload.runtime_id.clone();
        session.runtime_generation = session.runtime_generation.wrapping_add(1);
        session.selected_entity = None;
        session.selected_resource = None;
        session.entity_detail = None;
        session.resource_detail = None;
        session.selected_trace_seq = None;
        session.status_error = None;
        session.remote_refresh_needed = InspectorSessions::is_remote(&session, &sessions.catalog);
        session.dirty = true;
    }
}

fn on_filter(event: On<UiInput<InspectorFilterRequest>>, mut sessions: InspectorSessions) {
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.search = event.payload.search.clone();
        session.component_filter = event.payload.component_filter.clone();
        session.plugin_owner = event.payload.plugin_owner.clone();
        session.offset = event.payload.offset;
        session.remote_refresh_needed = InspectorSessions::is_remote(&session, &sessions.catalog);
        session.dirty = true;
    }
}

fn on_select_node(
    event: On<UiInput<InspectorSelectPluginRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.selected_plugin = event.payload.plugin_id.clone();
        session.dirty = true;
    }
}

fn on_select_entity(
    event: On<UiInput<InspectorSelectEntityRequest>>,
    mut sessions: InspectorSessions,
) {
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.selected_entity = event.payload.entity;
        session.selected_resource = None;
        session.remote_refresh_needed = InspectorSessions::is_remote(&session, &sessions.catalog);
        session.dirty = true;
    }
}

fn on_select_resource(
    event: On<UiInput<InspectorSelectResourceRequest>>,
    mut sessions: InspectorSessions,
) {
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.selected_resource = event.payload.resource_name.clone();
        session.selected_entity = None;
        session.remote_refresh_needed = InspectorSessions::is_remote(&session, &sessions.catalog);
        session.dirty = true;
    }
}

fn on_refresh(event: On<UiInput<InspectorRefreshRequest>>, mut sessions: InspectorSessions) {
    if let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) {
        session.status_error = None;
        session.remote_refresh_needed = InspectorSessions::is_remote(&session, &sessions.catalog);
        session.dirty = true;
    }
}

fn on_trace_toggle(
    event: On<UiInput<InspectorTraceToggleRequest>>,
    catalog: Res<ServiceRuntimeCatalog>,
    mut sessions: Query<&mut InspectorSession>,
    mut local_control: MessageWriter<InspectTraceControlRequest>,
    mut remote_control: MessageWriter<ServiceInspectControlRequest>,
) {
    let page = event.event_target();
    let Ok(mut session) = sessions.get_mut(page) else {
        return;
    };
    if InspectorSessions::is_remote(&session, &catalog) {
        remote_control.write(ServiceInspectControlRequest {
            page,
            generation: session.runtime_generation,
            recording: Some(event.payload.recording),
            clear: false,
        });
    } else {
        local_control.write(InspectTraceControlRequest {
            correlation_id: 0,
            recording: Some(event.payload.recording),
            clear: false,
        });
    }
    session.dirty = true;
}

fn on_trace_clear(
    event: On<UiInput<InspectorTraceClearRequest>>,
    catalog: Res<ServiceRuntimeCatalog>,
    mut sessions: Query<&mut InspectorSession>,
    mut local_control: MessageWriter<InspectTraceControlRequest>,
    mut remote_control: MessageWriter<ServiceInspectControlRequest>,
) {
    let page = event.event_target();
    let Ok(mut session) = sessions.get_mut(page) else {
        return;
    };
    session.selected_trace_seq = None;
    if InspectorSessions::is_remote(&session, &catalog) {
        remote_control.write(ServiceInspectControlRequest {
            page,
            generation: session.runtime_generation,
            recording: None,
            clear: true,
        });
    } else {
        local_control.write(InspectTraceControlRequest {
            correlation_id: 0,
            recording: None,
            clear: true,
        });
    }
    session.dirty = true;
}

fn on_trace_filter(
    event: On<UiInput<InspectorTraceFilterRequest>>,
    catalog: Res<ServiceRuntimeCatalog>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.trace_boundary = event.payload.boundary;
        session.trace_search = event.payload.search.clone();
        session.trace_entity = event.payload.entity;
        session.trace_from_seq = event.payload.from_seq;
        session.trace_to_seq = event.payload.to_seq;
        session.remote_refresh_needed = InspectorSessions::is_remote(&session, &catalog);
        session.dirty = true;
    }
}

fn on_select_trace(
    event: On<UiInput<InspectorSelectTraceRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.selected_trace_seq = event.payload.sequence;
        session.dirty = true;
    }
}

fn sync_url(mut sessions: Query<(&PageMetadata, &mut InspectorSession), Changed<PageMetadata>>) {
    for (metadata, mut session) in &mut sessions {
        let view = DebugRoute::from_url(&metadata.url).view;
        if session.view != view {
            session.view = view;
            session.dirty = true;
        }
    }
}

fn sync_subscriptions(
    catalog: Res<ServiceRuntimeCatalog>,
    external: Res<ExternalRuntimeCatalog>,
    mut query: Query<(&InspectorSession, &mut InspectSubscription)>,
) {
    for (session, mut sub) in &mut query {
        if !session.dirty || InspectorSessions::is_external(session, &catalog, &external) {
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
    catalog: Res<ServiceRuntimeCatalog>,
    external: Res<ExternalRuntimeCatalog>,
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
        let non_local = InspectorSessions::is_external(&session, &catalog, &external);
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
        let mut runtimes = projection.runtimes.clone();
        if let Some(service) = &catalog.target
            && !runtimes.iter().any(|row| row.id == service.id)
        {
            runtimes.push(service.clone());
        }
        for (row, _) in external.sockets.values() {
            if !runtimes.iter().any(|existing| existing.id == row.id) {
                runtimes.push(row.clone());
            }
        }
        for offline in external.offline.values() {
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
        let state = InspectorUiState::from((&*session, url.as_str(), runtimes));
        commands.trigger(UiStateWrite::<InspectorUiState>::from_event(page, &state));
    }
}
