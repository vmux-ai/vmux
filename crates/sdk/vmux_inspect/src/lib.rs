use std::sync::Arc;

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::inspect::{
    ConnectionStatus, EntityDetail, PluginGraphSnapshot, ResourceDetail, RuntimeKind,
    RuntimeTargetRow, SnapshotData, SnapshotSummary, TracePage, TraceQuery, WorldInspectQuery,
    WorldPage,
};
use vmux_ecs::CreatedAt;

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
            app.world_mut()
                .spawn((Name::new("Local runtime"), RuntimeIdentity::local_desktop()));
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
    count: u32,
}

impl InspectWatchers {
    pub fn attach(&mut self) {
        self.count = self.count.saturating_add(1);
    }

    pub fn detach(&mut self) {
        self.count = self.count.saturating_sub(1);
    }

    pub fn is_active(&self) -> bool {
        self.count > 0
    }

    pub fn count(&self) -> u32 {
        self.count
    }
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

    pub fn row(&self) -> RuntimeTargetRow {
        RuntimeTargetRow {
            id: self.id.clone(),
            kind: self.kind,
            label: self.label.clone(),
            target_profile: self.target_profile.clone(),
            sdk_revision: self.sdk_revision.clone(),
            pid: self.pid,
            status: ConnectionStatus::Connected,
            read_only: self.read_only,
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
    entries: Vec<DeclaredPlugin>,
}

impl PluginGraphCatalog {
    pub fn set(&mut self, entries: Vec<DeclaredPlugin>) {
        self.entries = entries;
    }

    pub fn entries(&self) -> &[DeclaredPlugin] {
        &self.entries
    }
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

impl SnapshotRecord {
    pub fn summary(&self, created_at: CreatedAt) -> SnapshotSummary {
        SnapshotSummary {
            id: self.id.clone(),
            label: self.label.clone(),
            created_at_ms: created_at.0,
            entity_count: self.entity_count,
            resource_count: self.resource_count,
            byte_size: self.byte_size,
            pinned: self.pinned,
            trace_sequence: self.trace_sequence,
        }
    }
}

#[derive(Component, Clone)]
pub struct CapturedSnapshot {
    pub payload: Arc<SnapshotData>,
}
