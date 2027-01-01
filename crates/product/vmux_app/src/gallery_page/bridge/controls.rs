use bevy_app::{App, Plugin};
use vmux_ecs::{UiEventMessagePlugin, UiStateMapPlugin};
use vmux_gallery::{
    CheckedRequest, ChoiceRequest, ClickRequest, CursorRequest, DialogRequest, DisabledRequest,
    MenuRequest, ProgressRequest, ResetRequest, Snapshot, TextRequest,
};

use super::super::contract::{
    GalleryCheckedRequest, GalleryChoiceRequest, GalleryClickRequest, GalleryCursorRequest,
    GalleryDialogRequest, GalleryDisabledRequest, GalleryMenuRequest, GalleryProgressRequest,
    GalleryResetRequest, GalleryTextRequest, GalleryUiState,
};

pub(super) struct ControlsBridgePlugin;

impl Plugin for ControlsBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStateMapPlugin::<Snapshot, GalleryUiState>::default(),
            UiEventMessagePlugin::<GalleryDisabledRequest, DisabledRequest> {
                map: |target, p| DisabledRequest {
                    target,
                    disabled: p.disabled,
                },
            },
            UiEventMessagePlugin::<GalleryTextRequest, TextRequest> {
                map: |target, p| TextRequest {
                    target,
                    revision: p.revision,
                    text: p.text.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryCheckedRequest, CheckedRequest> {
                map: |target, p| CheckedRequest {
                    target,
                    revision: p.revision,
                    checked: p.checked,
                },
            },
            UiEventMessagePlugin::<GalleryChoiceRequest, ChoiceRequest> {
                map: |target, p| ChoiceRequest {
                    target,
                    revision: p.revision,
                    choice: p.choice.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryDialogRequest, DialogRequest> {
                map: |target, p| DialogRequest {
                    target,
                    revision: p.revision,
                    open: p.open,
                },
            },
            UiEventMessagePlugin::<GalleryProgressRequest, ProgressRequest> {
                map: |target, p| ProgressRequest {
                    target,
                    revision: p.revision,
                    value: p.value,
                },
            },
            UiEventMessagePlugin::<GalleryClickRequest, ClickRequest> {
                map: |target, p| ClickRequest {
                    target,
                    revision: p.revision,
                    label: p.label.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryResetRequest, ResetRequest> {
                map: |target, _| ResetRequest { target },
            },
            UiEventMessagePlugin::<GalleryMenuRequest, MenuRequest> {
                map: |target, p| MenuRequest {
                    target,
                    revision: p.revision,
                    menu: p.menu.clone(),
                },
            },
            UiEventMessagePlugin::<GalleryCursorRequest, CursorRequest> {
                map: |target, p| CursorRequest {
                    target,
                    revision: p.revision,
                    cursor: p.cursor,
                },
            },
        ));
    }
}
