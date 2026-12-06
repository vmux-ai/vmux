use std::sync::Arc;

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::inspect::{
    ConnectionStatus, EntityDetail, PluginGraphSnapshot, ResourceDetail, RuntimeKind,
    RuntimeTargetRow, SnapshotData, SnapshotSummary, TracePage, TraceQuery, WorldInspectQuery,
    WorldPage,
};

pub use detail::{
    InspectEntityRequest, InspectEntityResponse, InspectResourceRequest, InspectResourceResponse,
    short_type_name,
};
pub use graph::{
    InspectGraphRequest, InspectGraphResponse, InspectRuntimesRequest, InspectRuntimesResponse,
    source_for_crate, source_for_type_name,
};
pub use mutate_value::{
    INSPECT_MUTATE_PERMISSION, InspectMutateComponentRequest, InspectMutateComponentResponse,
    InspectMutationUnlockRequest, InspectMutationUnlockResponse, InspectRollbackMutationRequest,
    InspectRollbackMutationResponse, MutationPolicy, MutationRollbackEntry, mutation_build_enabled,
};
pub use post_mortem::{MAX_POST_MORTEM_BYTES, MobileInspectOptIn, PostMortemArchive};
pub use redaction::RedactionRegistry;
pub use snapshot::{
    InspectDiffPrepareRequest, InspectDiffPrepared, InspectSnapshotCaptureRequest,
    InspectSnapshotCaptured, InspectSnapshotDeleteRequest, InspectSnapshotDeleted,
    InspectSnapshotPinRequest, InspectSnapshotPinned, InspectSnapshotsListRequest,
    InspectSnapshotsListed, MAX_PINNED, MAX_SNAPSHOTS, MAX_TOTAL_BYTES,
};
pub use trace::{
    InspectTraceControlRequest, InspectTraceControlResponse, InspectTraceQueryRequest,
    InspectTraceQueryResponse, MAX_TRACE_BYTES, MAX_TRACE_ENTRIES, TraceRecordRequest, TraceRing,
    TraceSession, TraceTapPlugin,
};
pub use world::{InspectWorldRequest, InspectWorldResponse};

mod detail;
pub mod diff;
mod graph;
mod mutate_value;
mod mutation;
mod post_mortem;
mod redaction;
mod reflect;
mod snapshot;
#[cfg(test)]
mod tests;
mod trace;
mod world;

pub struct InspectProbePlugin;

impl Plugin for InspectProbePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RedactionRegistry>()
            .init_resource::<PluginGraphCatalog>()
            .init_resource::<InspectWatchers>()
            .init_resource::<MobileInspectOptIn>()
            .configure_sets(Update, InspectProbeUpdateSet)
            .configure_sets(
                Last,
                (InspectProbeSet::Collect, InspectProbeSet::Finish).chain(),
            )
            .add_plugins((
                graph::GraphProbePlugin,
                world::WorldProbePlugin,
                detail::DetailProbePlugin,
                snapshot::SnapshotProbePlugin,
                mutation::MutationProbePlugin,
                TraceTapPlugin,
            ));
        if app
            .world_mut()
            .query::<&RuntimeIdentity>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Local runtime"),
                RuntimeIdentity::from(RuntimeKind::Desktop),
            ));
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InspectProbeUpdateSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InspectProbeSet {
    Collect,
    Finish,
}

#[derive(Resource, Default, Debug)]
pub struct InspectWatchers {
    pub count: u32,
}

#[derive(Component, Clone, Debug, Default)]
pub struct InspectSubscription {
    pub query: WorldInspectQuery,
    pub trace_query: TraceQuery,
    pub selected_entity: Option<u64>,
    pub selected_resource: Option<String>,
    pub dirty: bool,
}

#[derive(Component, Clone, Debug, Default)]
pub struct InspectProjection {
    pub runtimes: Vec<RuntimeTargetRow>,
    pub graph: PluginGraphSnapshot,
    pub world: WorldPage,
    pub trace: TracePage,
    pub entity_detail: Option<EntityDetail>,
    pub resource_detail: Option<ResourceDetail>,
    pub snapshots: Vec<SnapshotSummary>,
    pub revision: u64,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct RuntimeIdentity {
    pub id: String,
    pub kind: RuntimeKind,
    pub label: String,
    pub target_profile: String,
    pub sdk_revision: String,
    pub pid: u32,
    pub read_only: bool,
}

impl From<RuntimeKind> for RuntimeIdentity {
    fn from(kind: RuntimeKind) -> Self {
        let (prefix, label, target_profile) = match kind {
            RuntimeKind::Desktop => ("desktop", "Desktop", "desktop"),
            RuntimeKind::Service => ("service", "Service", "daemon"),
            RuntimeKind::Cli => ("cli", "CLI", "cli"),
            RuntimeKind::Mcp => ("mcp", "MCP", "mcp"),
            RuntimeKind::Mobile => ("mobile", "Mobile", "mobile"),
        };
        let pid = std::process::id();
        Self {
            id: format!("{prefix}-{pid}"),
            kind,
            label: label.to_string(),
            target_profile: target_profile.to_string(),
            sdk_revision: env!("CARGO_PKG_VERSION").to_string(),
            pid,
            read_only: true,
        }
    }
}

impl From<&RuntimeIdentity> for RuntimeTargetRow {
    fn from(identity: &RuntimeIdentity) -> Self {
        Self {
            id: identity.id.clone(),
            kind: identity.kind,
            label: identity.label.clone(),
            target_profile: identity.target_profile.clone(),
            sdk_revision: identity.sdk_revision.clone(),
            pid: identity.pid,
            status: ConnectionStatus::Connected,
            read_only: identity.read_only,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclaredPlugin {
    pub option: &'static str,
    pub feature: &'static str,
    pub compiled: bool,
    pub enabled: bool,
    pub plugins: &'static [&'static str],
    pub presets: &'static [&'static str],
    pub requires: &'static [&'static str],
    pub source_file: &'static str,
    pub source_line: u32,
}

#[derive(Resource, Default, Clone, Debug)]
pub struct PluginGraphCatalog {
    pub entries: Vec<DeclaredPlugin>,
}

#[derive(Component, Clone, Debug)]
pub struct SnapshotRecord {
    pub id: String,
    pub label: String,
    pub entity_count: u64,
    pub resource_count: u64,
    pub byte_size: u64,
    pub pinned: bool,
    pub trace_sequence: u64,
}

#[derive(Component, Clone)]
pub struct CapturedSnapshot {
    pub payload: Arc<SnapshotData>,
}
