use bevy_app::{App, Plugin};
use vmux_container::{
    ConfigureEngineRequest, InspectRequest, LogFilter, LogFilterRequest, ReadEngineLogsRequest,
    RemoveContainersRequest, RestartContainersRequest, Snapshot, StartContainersRequest,
    StartEngineRequest, StopContainersRequest, StopEngineRequest,
};
use vmux_ecs::{UiEventMessagePlugin, UiStateMapPlugin};

use super::contract::{
    ContainerChangeRemoveRequest, ContainerChangeRestartRequest, ContainerChangeStartRequest,
    ContainerChangeStopRequest, ContainerInspectRequest, ContainerLogFilterRequest,
    ContainerLogFilterUiState, ContainerLogsRequest, ContainerSettingsRequest,
    ContainerStartRequest, ContainerStopRequest, ContainerUiState,
};

pub(super) struct ContainerEventBridgePlugin;

impl Plugin for ContainerEventBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStateMapPlugin::<Snapshot, ContainerUiState>::default(),
            UiStateMapPlugin::<LogFilter, ContainerLogFilterUiState>::default(),
            UiEventMessagePlugin::<ContainerStartRequest, StartEngineRequest> {
                map: |target, _| StartEngineRequest { target },
            },
            UiEventMessagePlugin::<ContainerStopRequest, StopEngineRequest> {
                map: |target, _| StopEngineRequest { target },
            },
            UiEventMessagePlugin::<ContainerLogsRequest, ReadEngineLogsRequest> {
                map: |target, _| ReadEngineLogsRequest { target },
            },
            UiEventMessagePlugin::<ContainerSettingsRequest, ConfigureEngineRequest> {
                map: |target, p| ConfigureEngineRequest {
                    target,
                    shared_directory: p.shared_directory.clone(),
                    cpus: p.cpus,
                    memory_mib: p.memory_mib,
                },
            },
            UiEventMessagePlugin::<ContainerInspectRequest, InspectRequest> {
                map: |target, p| InspectRequest {
                    target,
                    id: p.id.clone(),
                    logs: p.logs,
                },
            },
            UiEventMessagePlugin::<ContainerChangeStartRequest, StartContainersRequest> {
                map: |target, p| StartContainersRequest {
                    target,
                    ids: p.ids.clone(),
                },
            },
            UiEventMessagePlugin::<ContainerChangeStopRequest, StopContainersRequest> {
                map: |target, p| StopContainersRequest {
                    target,
                    ids: p.ids.clone(),
                },
            },
            UiEventMessagePlugin::<ContainerChangeRestartRequest, RestartContainersRequest> {
                map: |target, p| RestartContainersRequest {
                    target,
                    ids: p.ids.clone(),
                },
            },
            UiEventMessagePlugin::<ContainerChangeRemoveRequest, RemoveContainersRequest> {
                map: |target, p| RemoveContainersRequest {
                    target,
                    ids: p.ids.clone(),
                },
            },
            UiEventMessagePlugin::<ContainerLogFilterRequest, LogFilterRequest> {
                map: |target, p| LogFilterRequest {
                    target,
                    pattern: p.pattern.clone(),
                },
            },
        ));
    }
}
