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
    mut requests: MessageReader<ToggleInspectOverlayRequest>,
    mut states: Query<&mut InspectOverlayState>,
) {
    let Ok(mut state) = states.single_mut() else {
        return;
    };
    for _ in requests.read() {
        state.open = !state.open;
    }
}

fn select_tab(
    mut requests: MessageReader<SetInspectTabRequest>,
    mut states: Query<&mut InspectOverlayState>,
) {
    let Ok(mut state) = states.single_mut() else {
        return;
    };
    for req in requests.read() {
        state.active_tab = req.tab;
    }
}

fn update_filter(
    mut requests: MessageReader<SetInspectFilterRequest>,
    mut states: Query<&mut InspectOverlayState>,
) {
    let Ok(mut state) = states.single_mut() else {
        return;
    };
    for req in requests.read() {
        state.filter_query = req.query.clone();
    }
}

fn select_entity(
    mut requests: MessageReader<SelectInspectEntityRequest>,
    mut states: Query<&mut InspectOverlayState>,
) {
    let Ok(mut state) = states.single_mut() else {
        return;
    };
    for req in requests.read() {
        state.selected_entity = req.entity_bits;
    }
}

fn record_events(
    mut requests: MessageReader<RecordInspectEventRequest>,
    states: Query<&InspectOverlayState>,
    clock: Res<Clock>,
    mut snapshots: Query<&mut InspectSnapshot>,
    mut cursors: Query<&mut OverlayCursor>,
) {
    let (Ok(state), Ok(mut snapshot), Ok(mut cursor)) = (
        states.single(),
        snapshots.single_mut(),
        cursors.single_mut(),
    ) else {
        return;
    };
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
