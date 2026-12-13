use bevy_app::prelude::*;
use bevy_cef::prelude::Receive;
use bevy_ecs::prelude::*;
use vmux_api::extension::{
    ExtensionPopupBoundsRequest, ExtensionPopupCloseRequest, ExtensionPopupOpenRequest,
    ExtensionPopupSizeEvent,
};
use vmux_ecs::{KeyboardOwner, UiEvent, UiStateWrite};
use vmux_flex::prelude::Visibility;
use vmux_layout::state::LayoutUiState;

use super::super::super::model::ExtensionPopup;
use super::{DismissRequest, ExtensionPopupBounds, ExtensionPopupSizeRequest, PopupHost};

pub(super) struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(open_request)
            .add_observer(bounds_request)
            .add_observer(close_request)
            .add_observer(size)
            .add_observer(dismiss);
    }
}

fn dismiss(trigger: On<Receive<DismissRequest>>, mut host: PopupHost) {
    if trigger.payload.channel != "vmux-extension-popup-close" {
        return;
    }
    let Ok((_, popup, _, id)) = host.popups.get(trigger.webview) else {
        return;
    };
    if id.is_none_or(|id| id.0 != trigger.payload.window_id) {
        return;
    }
    let owner = popup.owner;
    host.close(owner);
}

fn open_request(trigger: On<UiEvent<ExtensionPopupOpenRequest>>, mut host: PopupHost) {
    let Some(entry) = host.entry(&trigger.event().payload.id) else {
        return;
    };
    let Some(owner) = host.owner_for_surface(trigger.event_target()) else {
        return;
    };
    let Some(popup) = &entry.popup else { return };
    let url = format!("chrome-extension://{}/{popup}", entry.id);
    host.show(owner, entry, url, trigger.event().payload.anchor, None);
}

fn bounds_request(
    trigger: On<UiEvent<ExtensionPopupBoundsRequest>>,
    popups: Query<(Entity, &ExtensionPopup)>,
    mut commands: Commands,
) {
    let payload = &trigger.event().payload;
    let Some(bounds) =
        ExtensionPopupBounds::new(payload.left, payload.top, payload.width, payload.height)
    else {
        return;
    };
    for (entity, popup) in &popups {
        if popup.owner == trigger.event_target() {
            commands
                .entity(entity)
                .insert((bounds, Visibility::Visible, KeyboardOwner));
        }
    }
}

fn close_request(trigger: On<UiEvent<ExtensionPopupCloseRequest>>, mut host: PopupHost) {
    host.close(trigger.event_target());
}

fn size(
    trigger: On<Receive<ExtensionPopupSizeRequest>>,
    popups: Query<&ExtensionPopup>,
    mut commands: Commands,
) {
    let request = &trigger.payload;
    if request.channel != "vmux-extension-popup-size"
        || !request.width.is_finite()
        || !request.height.is_finite()
    {
        return;
    }
    let Ok(popup) = popups.get(trigger.event().webview) else {
        return;
    };
    commands.trigger(UiStateWrite::<LayoutUiState>::from_event(
        popup.owner,
        &ExtensionPopupSizeEvent {
            id: popup.extension_id.clone(),
            width: request.width.clamp(200.0, 360.0),
            height: request.height.max(80.0),
        },
    ));
}
