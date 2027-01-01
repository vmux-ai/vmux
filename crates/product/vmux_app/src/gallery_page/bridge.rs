use bevy_app::{App, Plugin};
use vmux_ecs::UiEventMessagePlugin;
use vmux_gallery::{
    ConfigureRequest, IconFilterRequest, IconSizeRequest, PresetRequest, SidebarFilterRequest,
    StatusRequest,
};

use super::contract::{
    GalleryConfigureRequest, GalleryIconFilterRequest, GalleryIconSizeRequest,
    GalleryPresetRequest, GallerySidebarFilterRequest, GalleryStatusRequest,
};

mod composer;
mod controls;

pub(super) struct GalleryEventBridgePlugin;

impl Plugin for GalleryEventBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            controls::ControlsBridgePlugin,
            composer::ComposerBridgePlugin,
            UiEventMessagePlugin::<GalleryStatusRequest, StatusRequest> {
                map: |target, p| StatusRequest {
                    target,
                    revision: p.revision,
                    status: p.status.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryConfigureRequest, ConfigureRequest> {
                map: |target, p| ConfigureRequest {
                    target,
                    revision: p.revision,
                    args: p.args.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryPresetRequest, PresetRequest> {
                map: |target, p| PresetRequest {
                    target,
                    revision: p.revision,
                    index: p.index,
                },
            },
            UiEventMessagePlugin::<GallerySidebarFilterRequest, SidebarFilterRequest> {
                map: |target, p| SidebarFilterRequest {
                    target,
                    filter: p.filter.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryIconFilterRequest, IconFilterRequest> {
                map: |target, p| IconFilterRequest {
                    target,
                    filter: p.filter.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryIconSizeRequest, IconSizeRequest> {
                map: |target, p| IconSizeRequest {
                    target,
                    size: p.size,
                },
            },
        ));
    }
}
