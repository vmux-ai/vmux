#[cfg(feature = "host")]
use bevy_ecs::prelude::{Component, Entity, Message};
#[cfg(feature = "host")]
pub use host::{InspectorPlugin, PromptDispatchRequest, Session};
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};
#[cfg(feature = "host")]
use vmux_api::inspect::{AgentPromptKind, MutationActor};
use vmux_api::inspect::{
    EcsSection, EntityDetail, InspectorEffect, InspectorView, MutationRecord, PluginGraphSnapshot,
    ResourceDetail, RuntimeTargetRow, SnapshotDiff, SnapshotSummary, TraceBoundary, TracePage,
    WorldPage,
};

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "ui")]
pub mod ui;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RouteView(pub InspectorView);

impl From<&str> for RouteView {
    fn from(raw: &str) -> Self {
        let without_fragment = raw.split('#').next().unwrap_or(raw);
        let without_query = without_fragment
            .split('?')
            .next()
            .unwrap_or(without_fragment);
        let path = match without_query.split_once("://") {
            Some((_, rest)) => rest.split_once('/').map_or("", |(_, tail)| tail),
            None => without_query,
        };
        let segment = path.split('/').find(|part| !part.is_empty());
        let view = match segment {
            Some("ecs" | "world") => InspectorView::Ecs,
            Some("timeline") => InspectorView::Timeline,
            Some("snapshots") => InspectorView::Snapshots,
            _ => InspectorView::Plugins,
        };
        Self(view)
    }
}

impl From<RouteView> for &'static str {
    fn from(route: RouteView) -> Self {
        match route.0 {
            InspectorView::Plugins => "plugins",
            InspectorView::Ecs => "ecs",
            InspectorView::Timeline => "timeline",
            InspectorView::Snapshots => "snapshots",
        }
    }
}

#[cfg_attr(feature = "host", derive(Component))]
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct Snapshot {
    pub route_url: Option<String>,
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

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectViewRequest {
    pub target: Entity,
    pub view: InspectorView,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectSectionRequest {
    pub target: Entity,
    pub section: EcsSection,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FilterRequest {
    pub target: Entity,
    pub search: String,
    pub component_filter: String,
    pub plugin_owner: String,
    pub offset: u32,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SelectPluginRequest {
    pub target: Entity,
    pub plugin_id: Option<String>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectEntityRequest {
    pub target: Entity,
    pub entity: Option<u64>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SelectResourceRequest {
    pub target: Entity,
    pub resource_name: Option<String>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefreshRequest {
    pub target: Entity,
    pub force: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SnapshotCaptureRequest {
    pub target: Entity,
    pub label: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SnapshotDeleteRequest {
    pub target: Entity,
    pub id: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SnapshotPinRequest {
    pub target: Entity,
    pub id: String,
    pub pinned: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SnapshotDiffRequest {
    pub target: Entity,
    pub before_id: String,
    pub after_id: Option<String>,
    pub live: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenSourceRequest {
    pub target: Entity,
    pub file: String,
    pub line: Option<u32>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PromptRequest {
    pub target: Entity,
    pub kind: AgentPromptKind,
    pub target_label: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SelectRuntimeRequest {
    pub target: Entity,
    pub runtime_id: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceToggleRequest {
    pub target: Entity,
    pub recording: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceClearRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TraceFilterRequest {
    pub target: Entity,
    pub boundary: Option<TraceBoundary>,
    pub search: String,
    pub entity: Option<u64>,
    pub from_seq: Option<u64>,
    pub to_seq: Option<u64>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectTraceRequest {
    pub target: Entity,
    pub sequence: Option<u64>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceLoadMoreRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleSidebarRequest {
    pub target: Entity,
    pub open: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceStreamModeRequest {
    pub target: Entity,
    pub stream_mode: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceStreamFollowRequest {
    pub target: Entity,
    pub follow_tail: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceStreamLevelRequest {
    pub target: Entity,
    pub level_bit: u8,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntitiesLoadMoreRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct LoadSnapshotFileRequest {
    pub target: Entity,
    pub path: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MutationUnlockRequest {
    pub target: Entity,
    pub unlocked: bool,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MutateComponentRequest {
    pub target: Entity,
    pub entity: u64,
    pub component_name: String,
    pub field_path: String,
    pub new_value_json: String,
    pub actor: MutationActor,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RollbackMutationRequest {
    pub target: Entity,
    pub mutation_id: String,
    pub actor: MutationActor,
}
