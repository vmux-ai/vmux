use bevy_app::{App, Plugin};
use vmux_ecs::UiEventMessagePlugin;
use vmux_gallery::{
    AgentRequest, AttachRequest, BranchRequest, EffortRequest, ModelRequest, PasteRequest,
    PermissionRequest, ProjectRequest, RemoveAttachmentRequest, StopRequest, SubmitRequest,
};

use super::super::contract::{
    GalleryAgentRequest, GalleryAttachRequest, GalleryBranchRequest, GalleryEffortRequest,
    GalleryModelRequest, GalleryPasteRequest, GalleryPermissionRequest, GalleryProjectRequest,
    GalleryRemoveAttachmentRequest, GalleryStopRequest, GallerySubmitRequest,
};

pub(super) struct ComposerBridgePlugin;

impl Plugin for ComposerBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventMessagePlugin::<GalleryAgentRequest, AgentRequest> {
                map: |target, p| AgentRequest {
                    target,
                    revision: p.revision,
                    value: p.value.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryModelRequest, ModelRequest> {
                map: |target, p| ModelRequest {
                    target,
                    revision: p.revision,
                    value: p.value.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryEffortRequest, EffortRequest> {
                map: |target, p| EffortRequest {
                    target,
                    revision: p.revision,
                    value: p.value.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryPermissionRequest, PermissionRequest> {
                map: |target, p| PermissionRequest {
                    target,
                    revision: p.revision,
                    value: p.value.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryProjectRequest, ProjectRequest> {
                map: |target, p| ProjectRequest {
                    target,
                    revision: p.revision,
                    value: p.value.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryBranchRequest, BranchRequest> {
                map: |target, p| BranchRequest {
                    target,
                    revision: p.revision,
                    value: p.value.clone(),
                },
            },
            UiEventMessagePlugin::<GallerySubmitRequest, SubmitRequest> {
                map: |target, p| SubmitRequest {
                    target,
                    revision: p.revision,
                },
            },
            UiEventMessagePlugin::<GalleryStopRequest, StopRequest> {
                map: |target, p| StopRequest {
                    target,
                    revision: p.revision,
                },
            },
            UiEventMessagePlugin::<GalleryAttachRequest, AttachRequest> {
                map: |target, p| AttachRequest {
                    target,
                    revision: p.revision,
                },
            },
            UiEventMessagePlugin::<GalleryRemoveAttachmentRequest, RemoveAttachmentRequest> {
                map: |target, p| RemoveAttachmentRequest {
                    target,
                    revision: p.revision,
                    index: p.index,
                },
            },
            UiEventMessagePlugin::<GalleryPasteRequest, PasteRequest> {
                map: |target, p| PasteRequest {
                    target,
                    revision: p.revision,
                },
            },
        ));
    }
}
