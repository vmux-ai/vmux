use bevy_app::{App, Plugin};
use vmux_ecs::UiEventMessagePlugin;
use vmux_inspector::{
    EntitiesLoadMoreRequest, LoadSnapshotFileRequest, OpenSourceRequest, PromptRequest,
    SelectRuntimeRequest, SnapshotCaptureRequest, SnapshotDeleteRequest, SnapshotDiffRequest,
    SnapshotPinRequest, ToggleSidebarRequest,
};

use super::contract::{
    InspectorAgentActionRequest, InspectorEntitiesLoadMoreRequest,
    InspectorLoadSnapshotFileRequest, InspectorOpenSourceRequest, InspectorSelectRuntimeRequest,
    InspectorSnapshotCaptureRequest, InspectorSnapshotDeleteRequest, InspectorSnapshotDiffRequest,
    InspectorSnapshotPinRequest, InspectorToggleSidebarRequest,
};

pub(super) struct ActionEventBridgePlugin;

impl Plugin for ActionEventBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventMessagePlugin::<InspectorSnapshotCaptureRequest, SnapshotCaptureRequest> {
                map: |target, p| SnapshotCaptureRequest {
                    target,
                    label: p.label.clone(),
                },
            },
            UiEventMessagePlugin::<InspectorSnapshotDeleteRequest, SnapshotDeleteRequest> {
                map: |target, p| SnapshotDeleteRequest {
                    target,
                    id: p.id.clone(),
                },
            },
            UiEventMessagePlugin::<InspectorSnapshotPinRequest, SnapshotPinRequest> {
                map: |target, p| SnapshotPinRequest {
                    target,
                    id: p.id.clone(),
                    pinned: p.pinned,
                },
            },
            UiEventMessagePlugin::<InspectorSnapshotDiffRequest, SnapshotDiffRequest> {
                map: |target, p| SnapshotDiffRequest {
                    target,
                    before_id: p.before_id.clone(),
                    after_id: p.after_id.clone(),
                    live: p.live,
                },
            },
            UiEventMessagePlugin::<InspectorOpenSourceRequest, OpenSourceRequest> {
                map: |target, p| OpenSourceRequest {
                    target,
                    file: p.file.clone(),
                    line: p.line,
                },
            },
            UiEventMessagePlugin::<InspectorAgentActionRequest, PromptRequest> {
                map: |target, p| PromptRequest {
                    target,
                    kind: p.kind,
                    target_label: p.target_label.clone(),
                },
            },
            UiEventMessagePlugin::<InspectorSelectRuntimeRequest, SelectRuntimeRequest> {
                map: |target, p| SelectRuntimeRequest {
                    target,
                    runtime_id: p.runtime_id.clone(),
                },
            },
            UiEventMessagePlugin::<InspectorToggleSidebarRequest, ToggleSidebarRequest> {
                map: |target, p| ToggleSidebarRequest {
                    target,
                    open: p.open,
                },
            },
            UiEventMessagePlugin::<InspectorEntitiesLoadMoreRequest, EntitiesLoadMoreRequest> {
                map: |target, _| EntitiesLoadMoreRequest { target },
            },
            UiEventMessagePlugin::<InspectorLoadSnapshotFileRequest, LoadSnapshotFileRequest> {
                map: |target, p| LoadSnapshotFileRequest {
                    target,
                    path: p.path.clone(),
                },
            },
        ));
    }
}
