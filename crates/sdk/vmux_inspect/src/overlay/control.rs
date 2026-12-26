use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_time::Clock;

use super::InspectOverlaySet;
use super::model::{
    InspectEventRecord, InspectOverlayState, InspectSnapshot, OverlayCursor,
    RecordInspectEventRequest, SelectInspectEntityRequest, SetInspectFilterRequest,
    SetInspectTabRequest, ToggleInspectOverlayRequest,
};

pub(super) struct ControlPlugin;

impl Plugin for ControlPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (toggle, select_tab, update_filter, select_entity)
                .chain()
                .in_set(InspectOverlaySet::Control),
        )
        .add_systems(Update, record_events.in_set(InspectOverlaySet::Events));
    }
}

fn toggle(
    mut requests: PopulatedMessageReader<ToggleInspectOverlayRequest>,
    mut state: Single<&mut InspectOverlayState>,
) {
    for _ in requests.read() {
        state.open = !state.open;
    }
}

fn select_tab(
    mut requests: PopulatedMessageReader<SetInspectTabRequest>,
    mut state: Single<&mut InspectOverlayState>,
) {
    for req in requests.read() {
        state.active_tab = req.tab;
    }
}

fn update_filter(
    mut requests: PopulatedMessageReader<SetInspectFilterRequest>,
    mut state: Single<&mut InspectOverlayState>,
) {
    for req in requests.read() {
        state.filter_query = req.query.clone();
    }
}

fn select_entity(
    mut requests: PopulatedMessageReader<SelectInspectEntityRequest>,
    mut state: Single<&mut InspectOverlayState>,
) {
    for req in requests.read() {
        state.selected_entity = req.entity_bits;
    }
}

fn record_events(
    mut requests: MessageReader<RecordInspectEventRequest>,
    state: Single<&InspectOverlayState>,
    clock: Res<Clock>,
    mut snapshot: Single<&mut InspectSnapshot>,
    mut cursor: Single<&mut OverlayCursor>,
) {
    for req in requests.read() {
        cursor.next_event_seq = cursor.next_event_seq.saturating_add(1);
        let timestamp_ms = u64::try_from(clock.unix_millis()).unwrap_or(0);
        snapshot.recent_events.push_back(InspectEventRecord {
            seq: cursor.next_event_seq,
            kind: req.kind.clone(),
            summary: req.summary.clone(),
            timestamp_ms,
        });
    }
    while snapshot.recent_events.len() > state.max_event_log {
        snapshot.recent_events.pop_front();
    }
}
