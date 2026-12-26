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
    TypeName,
};
pub use graph::{
    InspectGraphRequest, InspectGraphResponse, InspectRuntimesRequest, InspectRuntimesResponse,
    SourcePath,
};
pub use mutate_value::{
    INSPECT_MUTATE_PERMISSION, InspectMutateComponentRequest, InspectMutateComponentResponse,
    InspectMutationUnlockRequest, InspectMutationUnlockResponse, InspectRollbackMutationRequest,
    InspectRollbackMutationResponse, MUTATION_BUILD_ENABLED, MutationPolicy, MutationRollbackEntry,
};
pub use overlay::{
    DEFAULT_MAX_EVENT_LOG, ExportInspectJsonRequest, InspectEntitySummary, InspectEventRecord,
    InspectOverlayPlugin, InspectOverlaySet, InspectOverlayState, InspectResourceSummary,
    InspectSnapshot, InspectSnapshotUpdated, InspectTab, RecordInspectEventRequest,
    RefreshInspectSnapshotRequest, SelectInspectEntityRequest, SetInspectFilterRequest,
    SetInspectTabRequest, ToggleInspectOverlayRequest,
};
pub use post_mortem::{MAX_POST_MORTEM_BYTES, MobileInspectOptIn, PostMortemArchive};
pub use redaction::RedactionConfig;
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
mod overlay;
mod post_mortem;
mod redaction;
mod reflect;
mod snapshot;
#[cfg(test)]
mod tests;
mod trace;
mod world;

#[derive(Component)]
struct InspectRuntime;

pub struct InspectProbePlugin;

impl Plugin for InspectProbePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(Update, InspectProbeUpdateSet)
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
        let world = app.world_mut();
        let runtime = world
            .query_filtered::<Entity, With<InspectRuntime>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| {
                world
                    .spawn((Name::new("Inspect runtime"), InspectRuntime))
                    .id()
            });
        if world
            .query::<&PluginGraphCatalog>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(runtime)
                .insert(PluginGraphCatalog::default());
        }
        if world
            .query::<&InspectWatchers>()
            .iter(world)
            .next()
            .is_none()
        {
            world.entity_mut(runtime).insert(InspectWatchers::default());
        }
        if world
            .query::<&MobileInspectOptIn>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(runtime)
                .insert(MobileInspectOptIn::default());
        }
        if world
            .query::<&RedactionConfig>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Inspect redaction"), RedactionConfig::default()));
        }
        if world
            .query::<&RuntimeIdentity>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Local runtime"), RuntimeIdentity::local_desktop()));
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

#[derive(Component, Default, Debug)]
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

impl RuntimeIdentity {
    pub fn local_desktop() -> Self {
        Self {
            id: format!("desktop-{}", std::process::id()),
            kind: RuntimeKind::Desktop,
            label: "Desktop".to_string(),
            target_profile: "desktop".to_string(),
            sdk_revision: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            read_only: true,
        }
    }

    pub fn local_service() -> Self {
        Self {
            id: format!("service-{}", std::process::id()),
            kind: RuntimeKind::Service,
            label: "Service".to_string(),
            target_profile: "daemon".to_string(),
            sdk_revision: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            read_only: true,
        }
    }

    pub fn local_cli() -> Self {
        Self {
            id: format!("cli-{}", std::process::id()),
            kind: RuntimeKind::Cli,
            label: "CLI".to_string(),
            target_profile: "cli".to_string(),
            sdk_revision: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            read_only: true,
        }
    }

    pub fn local_mcp() -> Self {
        Self {
            id: format!("mcp-{}", std::process::id()),
            kind: RuntimeKind::Mcp,
            label: "MCP".to_string(),
            target_profile: "mcp".to_string(),
            sdk_revision: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            read_only: true,
        }
    }

    pub fn local_mobile() -> Self {
        Self {
            id: format!("mobile-{}", std::process::id()),
            kind: RuntimeKind::Mobile,
            label: "Mobile".to_string(),
            target_profile: "mobile".to_string(),
            sdk_revision: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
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

#[derive(Component, Default, Clone, Debug)]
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
