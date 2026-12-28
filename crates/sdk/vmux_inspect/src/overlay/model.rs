use std::collections::VecDeque;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

pub const DEFAULT_MAX_EVENT_LOG: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tab {
    #[default]
    Entities,
    Resources,
    Events,
    Performance,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayState {
    pub open: bool,
    pub active_tab: Tab,
    pub filter_query: String,
    pub selected_entity: Option<u64>,
    pub max_event_log: usize,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self {
            open: false,
            active_tab: Tab::Entities,
            filter_query: String::new(),
            selected_entity: None,
            max_event_log: DEFAULT_MAX_EVENT_LOG,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitySummary {
    pub entity_bits: u64,
    pub name: Option<String>,
    pub component_count: usize,
    pub components: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceSummary {
    pub type_name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRecord {
    pub seq: u64,
    pub kind: String,
    pub summary: String,
    pub timestamp_ms: u64,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub revision: u64,
    pub entity_count: usize,
    pub entities: Vec<EntitySummary>,
    pub resources: Vec<ResourceSummary>,
    pub recent_events: VecDeque<EventRecord>,
    pub json_export: Option<String>,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToggleInspectOverlayRequest;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetInspectTabRequest {
    pub tab: Tab,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetInspectFilterRequest {
    pub query: String,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectInspectEntityRequest {
    pub entity_bits: Option<u64>,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshInspectSnapshotRequest;

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordInspectEventRequest {
    pub kind: String,
    pub summary: String,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportInspectJsonRequest;

#[derive(Message, Event, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotUpdated {
    pub revision: u64,
    pub entity_count: usize,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct OverlayCursor {
    pub(super) next_event_seq: u64,
    pub(super) last_notified_revision: u64,
}
