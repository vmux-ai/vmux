#[cfg(feature = "feature-flags")]
pub use feature_flags::FeaturePagePlugin;
#[cfg(any(feature = "host", feature = "tool"))]
pub use flags::FlagToolPlugin;
#[cfg(feature = "host")]
pub use flags::{SettingsFlagsHost, SettingsFlagsPlugin};
#[cfg(feature = "host")]
pub use host::InspectorPlugin;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::inspect::{
    AgentPromptKind, EcsSection, EntityDetail, InspectorEffect, InspectorView, MutationActor,
    MutationRecord, PluginGraphSnapshot, ResourceDetail, RuntimeTargetRow, SnapshotDiff,
    SnapshotSummary, TraceBoundary, TracePage, WorldPage,
};

#[cfg(feature = "feature-flags")]
pub mod feature_flags;
pub mod flags;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "ui")]
pub mod ui;

#[cfg(any(feature = "host", feature = "tool"))]
#[vmux_manifest::manifest("vmux.ron")]
pub(crate) struct Feature;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugRoute {
    pub view: InspectorView,
}

impl DebugRoute {
    pub fn from_url(url: &str) -> Self {
        let Some(route) = vmux_api::VmuxRoute::parse(url) else {
            return Self {
                view: InspectorView::Plugins,
            };
        };
        let view = match route.path_segments().next() {
            Some("ecs" | "world") => InspectorView::Ecs,
            Some("timeline") => InspectorView::Timeline,
            Some("snapshots") => InspectorView::Snapshots,
            _ => InspectorView::Plugins,
        };
        Self { view }
    }

    pub fn url(self) -> &'static str {
        match self.view {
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
                    url: DebugRoute { view }.url().into(),
                }),
                ..Default::default()
            })
            .collect();
        let active_label_key = views
            .into_iter()
            .find_map(|(view, key)| (view == route.view).then_some(key))
            .unwrap_or("inspector-tab-plugins");
        Self {
            url: route.url().into(),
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
                    label_key: active_label_key.into(),
                    intent: Some(AddressIntent::Navigate {
                        url: route.url().into(),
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
