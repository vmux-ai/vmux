use bevy::prelude::{
    Add, App, Changed, Component, Entity, EntityEvent, IntoScheduleConfigs, Last, On, Plugin,
    Query, Remove, ResMut, Update, World,
};
use bevy_cef::prelude::UiInput;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::inspect::{
    EcsSection, EntityDetail, InspectorEffect, InspectorEffectKind, InspectorView,
    PluginGraphSnapshot, ResourceDetail, RuntimeTargetRow, SnapshotDiff, SnapshotSummary,
    WorldPage,
};
use vmux_ecs::{PageMetadata, UiState, UiStateEmitSet, UiStatePlugin, UiStateWrite, UnixMillis};
use vmux_inspect::{
    InspectProbeSet, InspectWatchers, RedactionRegistry, RuntimeIdentity, WorldInspectQuery,
    detail, graph, has_active_watchers, snapshot, world as inspect_world,
};

use crate::{
    DebugRoute, InspectorFilterRequest, InspectorRefreshRequest, InspectorSelectEntityRequest,
    InspectorSelectPluginRequest, InspectorSelectResourceRequest, InspectorSelectSectionRequest,
    InspectorSelectViewRequest, InspectorUiState,
};

pub(super) struct SessionPlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiStatePlugin::<InspectorUiState>::default())
            .add_observer(on_add)
            .add_observer(on_remove)
            .add_observer(on_select_view)
            .add_observer(on_select_section)
            .add_observer(on_filter)
            .add_observer(on_select_plugin)
            .add_observer(on_select_entity)
            .add_observer(on_select_resource)
            .add_observer(on_refresh)
            .add_systems(
                Update,
                sync_url.after(bevy_cef::prelude::UiEventSystems::Flush),
            )
            .add_systems(
                Last,
                project_sessions
                    .in_set(InspectProbeSet)
                    .before(UiStateEmitSet)
                    .run_if(has_active_watchers),
            );
    }
}

#[derive(Component, Default)]
#[require(UiState<InspectorUiState>)]
pub(crate) struct InspectorSession {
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
    pub(crate) status_error: Option<String>,
    pub(crate) last_updated_ms: i64,
    pub(crate) effect: InspectorEffect,
    pub(crate) dirty: bool,
}

impl InspectorSession {
    pub(crate) fn set_effect(&mut self, kind: InspectorEffectKind, message: impl Into<String>) {
        self.effect = InspectorEffect {
            revision: self.effect.revision.wrapping_add(1),
            kind,
            message: message.into(),
        };
        self.dirty = true;
    }

    pub(crate) fn address(&self, url: &str) -> PageAddress {
        let tabs = [
            InspectorView::Plugins,
            InspectorView::Ecs,
            InspectorView::Snapshots,
        ];
        let mut options = Vec::new();
        for view in tabs {
            let route = DebugRoute { view };
            options.push(AddressOption {
                label_key: route.title_key().into(),
                intent: Some(AddressIntent::Navigate {
                    url: route.url().into(),
                }),
                ..Default::default()
            });
        }
        let current_route = DebugRoute { view: self.view };
        PageAddress {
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
        }
    }

    fn to_ui_state(&self, url: &str, runtimes: Vec<RuntimeTargetRow>) -> InspectorUiState {
        let active_runtime = runtimes
            .first()
            .map(|row| row.id.clone())
            .unwrap_or_default();
        InspectorUiState {
            address: self.address(url),
            runtimes,
            active_runtime,
            view: self.view,
            section: self.section,
            search: self.search.clone(),
            component_filter: self.component_filter.clone(),
            plugin_owner: self.plugin_owner.clone(),
            selected_plugin: self.selected_plugin.clone(),
            selected_entity: self.selected_entity,
            selected_resource: self.selected_resource.clone(),
            compare_before: self.compare_before.clone(),
            compare_after: self.compare_after.clone(),
            compare_live: self.compare_live,
            graph: self.graph.clone(),
            world: self.world.clone(),
            entity_detail: self.entity_detail.clone(),
            resource_detail: self.resource_detail.clone(),
            snapshots: self.snapshots.clone(),
            diff: self.diff.clone(),
            diff_pending: self.diff_pending,
            status_error: self.status_error.clone(),
            last_updated_ms: self.last_updated_ms,
            effect: self.effect.clone(),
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

fn on_filter(
    event: On<UiInput<InspectorFilterRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.search = event.payload.search.clone();
        session.component_filter = event.payload.component_filter.clone();
        session.plugin_owner = event.payload.plugin_owner.clone();
        session.offset = event.payload.offset;
        session.dirty = true;
    }
}

fn on_select_plugin(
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
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.selected_entity = event.payload.entity;
        session.selected_resource = None;
        session.dirty = true;
    }
}

fn on_select_resource(
    event: On<UiInput<InspectorSelectResourceRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.selected_resource = event.payload.resource_name.clone();
        session.selected_entity = None;
        session.dirty = true;
    }
}

fn on_refresh(
    event: On<UiInput<InspectorRefreshRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.status_error = None;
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

fn project_sessions(world: &mut World) {
    let dirty_pages: Vec<Entity> = {
        let mut query = world.query::<(Entity, &InspectorSession)>();
        query
            .iter(world)
            .filter(|(_, session)| session.dirty)
            .map(|(entity, _)| entity)
            .collect()
    };
    if dirty_pages.is_empty() {
        return;
    }
    let redaction = world
        .get_resource::<RedactionRegistry>()
        .cloned()
        .unwrap_or_default();
    let runtimes: Vec<RuntimeTargetRow> = {
        let mut query = world.query::<&RuntimeIdentity>();
        query.iter(world).map(RuntimeIdentity::row).collect()
    };
    let graph_snapshot = graph::read(world);
    let snapshots = snapshot::list(world);
    let now_ms = UnixMillis::now().0;

    for page in dirty_pages {
        let Some((query, selected_entity, selected_resource, url)) =
            world.get::<InspectorSession>(page).map(|session| {
                let query = WorldInspectQuery {
                    search: session.search.clone(),
                    component_filter: (!session.component_filter.is_empty())
                        .then(|| session.component_filter.clone()),
                    plugin_owner: (!session.plugin_owner.is_empty())
                        .then(|| session.plugin_owner.clone()),
                    offset: session.offset,
                    limit: 100,
                };
                let url = world
                    .get::<PageMetadata>(page)
                    .map(|meta| meta.url.clone())
                    .unwrap_or_else(|| DebugRoute { view: session.view }.url().to_string());
                (
                    query,
                    session.selected_entity,
                    session.selected_resource.clone(),
                    url,
                )
            })
        else {
            continue;
        };

        let world_page = inspect_world::read_page(world, &query, &redaction);
        let entity_detail = selected_entity
            .and_then(Entity::try_from_bits)
            .and_then(|entity| detail::read_entity(world, entity, &redaction));
        let resource_detail = selected_resource
            .as_deref()
            .and_then(|name| detail::read_resource(world, name, &redaction));

        let ui_state = if let Some(mut session) = world.get_mut::<InspectorSession>(page) {
            session.graph = graph_snapshot.clone();
            session.world = world_page;
            session.entity_detail = entity_detail;
            session.resource_detail = resource_detail;
            session.snapshots = snapshots.clone();
            session.last_updated_ms = now_ms;
            session.dirty = false;
            Some(session.to_ui_state(&url, runtimes.clone()))
        } else {
            None
        };
        if let Some(state) = ui_state {
            world.trigger(UiStateWrite::<InspectorUiState>::from_event(page, &state));
        }
    }
}
