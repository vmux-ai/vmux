use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::inspect::{
    AgentPromptKind, EcsSection, EntityDetail, InspectorEffect, InspectorView, MutationActor,
    MutationRecord, PluginGraphSnapshot, ResourceDetail, RuntimeTargetRow, SnapshotDiff,
    SnapshotSummary, TraceBoundary, TracePage, WorldPage,
};
use vmux_api::{BuiltinIcon, VmuxRoute};
use vmux_inspector::Snapshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DebugRoute {
    pub(super) view: InspectorView,
}

impl From<&str> for DebugRoute {
    fn from(url: &str) -> Self {
        let Ok(route) = VmuxRoute::try_from(url) else {
            return Self {
                view: InspectorView::Plugins,
            };
        };
        let view = match Vec::<&str>::from(&route).first().copied() {
            Some("ecs" | "world") => InspectorView::Ecs,
            Some("timeline") => InspectorView::Timeline,
            Some("snapshots") => InspectorView::Snapshots,
            _ => InspectorView::Plugins,
        };
        Self { view }
    }
}

impl From<DebugRoute> for &'static str {
    fn from(route: DebugRoute) -> Self {
        match route.view {
            InspectorView::Plugins => "vmux://debug/plugins",
            InspectorView::Ecs => "vmux://debug/ecs",
            InspectorView::Timeline => "vmux://debug/timeline",
            InspectorView::Snapshots => "vmux://debug/snapshots",
        }
    }
}

impl From<DebugRoute> for PageAddress {
    fn from(route: DebugRoute) -> Self {
        let views = [
            (InspectorView::Plugins, "inspector-tab-plugins"),
            (InspectorView::Ecs, "inspector-tab-ecs"),
            (InspectorView::Timeline, "inspector-tab-timeline"),
            (InspectorView::Snapshots, "inspector-tab-snapshots"),
        ];
        let options = views
            .into_iter()
            .map(|(view, label_key)| AddressOption {
                label_key: label_key.into(),
                intent: Some(AddressIntent::Navigate {
                    url: <&'static str>::from(DebugRoute { view }).into(),
                }),
                ..Default::default()
            })
            .collect();
        let active_label_key = views
            .into_iter()
            .find_map(|(view, key)| (view == route.view).then_some(key))
            .unwrap_or("inspector-tab-plugins");
        let route_url = <&'static str>::from(route);
        Self {
            url: route_url.into(),
            current: AddressOption {
                label_key: "inspector-title".into(),
                icon: Some(BuiltinIcon::Activity),
                intent: Some(AddressIntent::Navigate {
                    url: "vmux://debug/".into(),
                }),
                ..Default::default()
            },
            fixed: vec![AddressCrumb {
                entry: AddressOption {
                    label_key: active_label_key.into(),
                    intent: Some(AddressIntent::Navigate {
                        url: route_url.into(),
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
}

#[vmux_api::ui_state(Default)]
pub struct InspectorUiState {
    pub address: PageAddress,
    pub runtimes: Vec<RuntimeTargetRow>,
    pub active_runtime: String,
    pub view: InspectorView,
    pub section: EcsSection,
    pub search: String,
    pub component_filter: String,
    pub plugin_owner: String,
    pub selected_plugin: Option<String>,
    pub selected_entity: Option<u64>,
    pub selected_resource: Option<String>,
    pub compare_before: Option<String>,
    pub compare_after: Option<String>,
    pub compare_live: bool,
    pub graph: PluginGraphSnapshot,
    pub world: WorldPage,
    pub entity_detail: Option<EntityDetail>,
    pub resource_detail: Option<ResourceDetail>,
    pub snapshots: Vec<SnapshotSummary>,
    pub diff: Option<SnapshotDiff>,
    pub diff_pending: bool,
    pub trace: TracePage,
    pub trace_has_more: bool,
    pub trace_loading_more: bool,
    pub entities_loading_more: bool,
    pub trace_boundary: Option<TraceBoundary>,
    pub trace_search: String,
    pub trace_entity: Option<u64>,
    pub trace_from_seq: Option<u64>,
    pub trace_to_seq: Option<u64>,
    pub selected_trace_seq: Option<u64>,
    pub sidebar_collapsed: bool,
    pub trace_stream_mode: bool,
    pub trace_stream_unfollow: bool,
    pub trace_stream_level_mask: u8,
    pub mutation_build_enabled: bool,
    pub mutation_unlocked: bool,
    pub mutations: Vec<MutationRecord>,
    pub status_error: Option<String>,
    pub last_updated_ms: i64,
    pub effect: InspectorEffect,
}

impl From<&Snapshot> for InspectorUiState {
    fn from(snapshot: &Snapshot) -> Self {
        let mut address = PageAddress::from(DebugRoute {
            view: snapshot.view,
        });
        if let Some(url) = &snapshot.route_url {
            address.url = url.clone();
        }
        Self {
            address,
            runtimes: snapshot.runtimes.clone(),
            active_runtime: snapshot.active_runtime.clone(),
            view: snapshot.view,
            section: snapshot.section,
            search: snapshot.search.clone(),
            component_filter: snapshot.component_filter.clone(),
            plugin_owner: snapshot.plugin_owner.clone(),
            selected_plugin: snapshot.selected_plugin.clone(),
            selected_entity: snapshot.selected_entity,
            selected_resource: snapshot.selected_resource.clone(),
            compare_before: snapshot.compare_before.clone(),
            compare_after: snapshot.compare_after.clone(),
            compare_live: snapshot.compare_live,
            graph: snapshot.graph.clone(),
            world: snapshot.world.clone(),
            entity_detail: snapshot.entity_detail.clone(),
            resource_detail: snapshot.resource_detail.clone(),
            snapshots: snapshot.snapshots.clone(),
            diff: snapshot.diff.clone(),
            diff_pending: snapshot.diff_pending,
            trace: snapshot.trace.clone(),
            trace_has_more: snapshot.trace_has_more,
            trace_loading_more: snapshot.trace_loading_more,
            entities_loading_more: snapshot.entities_loading_more,
            trace_boundary: snapshot.trace_boundary,
            trace_search: snapshot.trace_search.clone(),
            trace_entity: snapshot.trace_entity,
            trace_from_seq: snapshot.trace_from_seq,
            trace_to_seq: snapshot.trace_to_seq,
            selected_trace_seq: snapshot.selected_trace_seq,
            sidebar_collapsed: snapshot.sidebar_collapsed,
            trace_stream_mode: snapshot.trace_stream_mode,
            trace_stream_unfollow: snapshot.trace_stream_unfollow,
            trace_stream_level_mask: snapshot.trace_stream_level_mask,
            mutation_build_enabled: snapshot.mutation_build_enabled,
            mutation_unlocked: snapshot.mutation_unlocked,
            mutations: snapshot.mutations.clone(),
            status_error: snapshot.status_error.clone(),
            last_updated_ms: snapshot.last_updated_ms,
            effect: snapshot.effect.clone(),
        }
    }
}

impl From<&InspectorUiState> for Snapshot {
    fn from(state: &InspectorUiState) -> Self {
        Self {
            route_url: Some(state.address.url.clone()),
            runtimes: state.runtimes.clone(),
            active_runtime: state.active_runtime.clone(),
            view: state.view,
            section: state.section,
            search: state.search.clone(),
            component_filter: state.component_filter.clone(),
            plugin_owner: state.plugin_owner.clone(),
            selected_plugin: state.selected_plugin.clone(),
            selected_entity: state.selected_entity,
            selected_resource: state.selected_resource.clone(),
            compare_before: state.compare_before.clone(),
            compare_after: state.compare_after.clone(),
            compare_live: state.compare_live,
            graph: state.graph.clone(),
            world: state.world.clone(),
            entity_detail: state.entity_detail.clone(),
            resource_detail: state.resource_detail.clone(),
            snapshots: state.snapshots.clone(),
            diff: state.diff.clone(),
            diff_pending: state.diff_pending,
            trace: state.trace.clone(),
            trace_has_more: state.trace_has_more,
            trace_loading_more: state.trace_loading_more,
            entities_loading_more: state.entities_loading_more,
            trace_boundary: state.trace_boundary,
            trace_search: state.trace_search.clone(),
            trace_entity: state.trace_entity,
            trace_from_seq: state.trace_from_seq,
            trace_to_seq: state.trace_to_seq,
            selected_trace_seq: state.selected_trace_seq,
            sidebar_collapsed: state.sidebar_collapsed,
            trace_stream_mode: state.trace_stream_mode,
            trace_stream_unfollow: state.trace_stream_unfollow,
            trace_stream_level_mask: state.trace_stream_level_mask,
            mutation_build_enabled: state.mutation_build_enabled,
            mutation_unlocked: state.mutation_unlocked,
            mutations: state.mutations.clone(),
            status_error: state.status_error.clone(),
            last_updated_ms: state.last_updated_ms,
            effect: state.effect.clone(),
        }
    }
}

#[vmux_api::ui_event]
pub struct InspectorSelectViewRequest {
    pub view: InspectorView,
}

#[vmux_api::ui_event]
pub struct InspectorSelectSectionRequest {
    pub section: EcsSection,
}

#[vmux_api::ui_event]
pub struct InspectorFilterRequest {
    pub search: String,
    pub component_filter: String,
    pub plugin_owner: String,
    pub offset: u32,
}

#[vmux_api::ui_event]
pub struct InspectorSelectPluginRequest {
    pub plugin_id: Option<String>,
}

#[vmux_api::ui_event]
pub struct InspectorSelectEntityRequest {
    pub entity: Option<u64>,
}

#[vmux_api::ui_event]
pub struct InspectorSelectResourceRequest {
    pub resource_name: Option<String>,
}

#[vmux_api::ui_event]
pub struct InspectorRefreshRequest {
    pub force: bool,
}

#[vmux_api::ui_event]
pub struct InspectorSnapshotCaptureRequest {
    pub label: String,
}

#[vmux_api::ui_event]
pub struct InspectorSnapshotDeleteRequest {
    pub id: String,
}

#[vmux_api::ui_event]
pub struct InspectorSnapshotPinRequest {
    pub id: String,
    pub pinned: bool,
}

#[vmux_api::ui_event]
pub struct InspectorSnapshotDiffRequest {
    pub before_id: String,
    pub after_id: Option<String>,
    pub live: bool,
}

#[vmux_api::ui_event]
pub struct InspectorOpenSourceRequest {
    pub file: String,
    pub line: Option<u32>,
}

#[vmux_api::ui_event]
pub struct InspectorAgentActionRequest {
    pub kind: AgentPromptKind,
    pub target_label: String,
}

#[vmux_api::ui_event]
pub struct InspectorSelectRuntimeRequest {
    pub runtime_id: String,
}

#[vmux_api::ui_event]
pub struct InspectorTraceToggleRequest {
    pub recording: bool,
}

#[vmux_api::ui_event]
pub struct InspectorTraceClearRequest;

#[vmux_api::ui_event]
pub struct InspectorTraceFilterRequest {
    pub boundary: Option<TraceBoundary>,
    pub search: String,
    pub entity: Option<u64>,
    pub from_seq: Option<u64>,
    pub to_seq: Option<u64>,
}

#[vmux_api::ui_event]
pub struct InspectorSelectTraceRequest {
    pub sequence: Option<u64>,
}

#[vmux_api::ui_event]
pub struct InspectorTraceLoadMoreRequest;

#[vmux_api::ui_event]
pub struct InspectorToggleSidebarRequest {
    pub open: bool,
}

#[vmux_api::ui_event]
pub struct InspectorTraceStreamModeRequest {
    pub stream_mode: bool,
}

#[vmux_api::ui_event]
pub struct InspectorTraceStreamFollowRequest {
    pub follow_tail: bool,
}

#[vmux_api::ui_event]
pub struct InspectorTraceStreamLevelRequest {
    pub level_bit: u8,
}

#[vmux_api::ui_event]
pub struct InspectorEntitiesLoadMoreRequest;

#[vmux_api::ui_event]
pub struct InspectorLoadSnapshotFileRequest {
    pub path: String,
}

#[vmux_api::ui_event]
pub struct InspectorMutationUnlockRequest {
    pub unlocked: bool,
}

#[vmux_api::ui_event]
pub struct InspectorMutateComponentRequest {
    pub entity: u64,
    pub component_name: String,
    pub field_path: String,
    pub new_value_json: String,
    pub actor: MutationActor,
}

#[vmux_api::ui_event]
pub struct InspectorRollbackMutationRequest {
    pub mutation_id: String,
    pub actor: MutationActor,
}
