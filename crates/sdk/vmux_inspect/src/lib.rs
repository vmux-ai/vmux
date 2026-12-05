use std::sync::Arc;

use bevy_app::{App, Last, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::inspect::{ConnectionStatus, RuntimeKind, RuntimeTargetRow, SnapshotSummary};
use vmux_ecs::CreatedAt;

pub use redaction::RedactionRegistry;
pub use snapshot::SnapshotData;
pub use world::WorldInspectQuery;

pub mod detail;
pub mod diff;
pub mod graph;
mod redaction;
mod reflect;
pub mod snapshot;
#[cfg(test)]
mod tests;
pub mod world;

pub struct InspectProbePlugin;

impl Plugin for InspectProbePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RedactionRegistry>()
            .init_resource::<PluginGraphCatalog>()
            .init_resource::<InspectWatchers>()
            .configure_sets(Last, InspectProbeSet);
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
pub struct InspectProbeSet;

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

pub fn has_active_watchers(watchers: Option<Res<InspectWatchers>>) -> bool {
    watchers.is_some_and(|watchers| watchers.is_active())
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
        }
    }
}

#[derive(Component, Clone)]
pub struct CapturedSnapshot {
    pub payload: Arc<SnapshotData>,
}
