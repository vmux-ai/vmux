use bevy_app::{App, Plugin};
use vmux_ecs::UiEventMessagePlugin;
use vmux_simulator::{
    LogsClearRequest, LogsFilterRequest, LogsRefreshRequest, RecordToggleRequest,
    SaveBaselineRequest, ToggleLogsRequest, VisualDiffRequest,
};

use super::contract::{
    SimulatorLogsClearRequest, SimulatorLogsFilterRequest, SimulatorLogsRefreshRequest,
    SimulatorRecordToggleRequest, SimulatorSaveBaselineRequest, SimulatorToggleLogsRequest,
    SimulatorVisualDiffRequest,
};

pub(super) struct SimulatorMediaBridgePlugin;

impl Plugin for SimulatorMediaBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventMessagePlugin::<SimulatorRecordToggleRequest, RecordToggleRequest> {
                map: |target, _| RecordToggleRequest { target },
            },
            UiEventMessagePlugin::<SimulatorSaveBaselineRequest, SaveBaselineRequest> {
                map: |target, _| SaveBaselineRequest { target },
            },
            UiEventMessagePlugin::<SimulatorVisualDiffRequest, VisualDiffRequest> {
                map: |target, _| VisualDiffRequest { target },
            },
            UiEventMessagePlugin::<SimulatorToggleLogsRequest, ToggleLogsRequest> {
                map: |target, _| ToggleLogsRequest { target },
            },
            UiEventMessagePlugin::<SimulatorLogsFilterRequest, LogsFilterRequest> {
                map: |target, p| LogsFilterRequest {
                    target,
                    query: p.query.clone(),
                },
            },
            UiEventMessagePlugin::<SimulatorLogsRefreshRequest, LogsRefreshRequest> {
                map: |target, _| LogsRefreshRequest { target },
            },
            UiEventMessagePlugin::<SimulatorLogsClearRequest, LogsClearRequest> {
                map: |target, _| LogsClearRequest { target },
            },
        ));
    }
}
