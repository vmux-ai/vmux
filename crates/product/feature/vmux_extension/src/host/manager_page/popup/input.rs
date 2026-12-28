use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::extension::{
    ExtensionPopupBoundsRequest, ExtensionPopupCloseRequest, ExtensionPopupOpenRequest,
    ExtensionPopupSizeEvent,
};
use vmux_cef::prelude::Receive;
use vmux_contract::layout::projection::ExtensionPopupSizeProjection;
use vmux_ecs::{KeyboardOwner, UiEvent};
use vmux_flex::prelude::Visibility;

use super::super::super::model::ExtensionPopup;
use super::lifecycle::{PopupCloser, PopupLifecycle};
use super::{DismissRequest, ExtensionPopupBounds, ExtensionPopupSizeRequest, PopupLookup};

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

fn dismiss(trigger: On<Receive<DismissRequest>>, mut closer: PopupCloser) {
    if trigger.payload.channel != "vmux-extension-popup-close" {
        return;
    }
    let Ok((_, popup, _, id)) = closer.popups.get(trigger.webview) else {
        return;
    };
    if id.is_none_or(|id| id.0 != trigger.payload.window_id) {
        return;
    }
    let owner = popup.owner;
    closer.close(owner);
}

fn open_request(
    trigger: On<UiEvent<ExtensionPopupOpenRequest>>,
    lookup: PopupLookup,
    mut lifecycle: PopupLifecycle,
) {
    let Some(entry) = lookup.entry(&trigger.event().payload.id) else {
        return;
    };
    let Some(owner) = lookup.owner_for_surface(trigger.event_target()) else {
        return;
    };
    let Some(popup) = &entry.popup else { return };
    let url = format!("chrome-extension://{}/{popup}", entry.id);
    lifecycle.show(owner, entry, url, trigger.event().payload.anchor, None);
}

fn bounds_request(
    trigger: On<UiEvent<ExtensionPopupBoundsRequest>>,
    popups: Query<(Entity, &ExtensionPopup)>,
    mut commands: Commands,
) {
    let payload = &trigger.event().payload;
    let Ok(bounds) =
        ExtensionPopupBounds::try_from((payload.left, payload.top, payload.width, payload.height))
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

fn close_request(trigger: On<UiEvent<ExtensionPopupCloseRequest>>, mut closer: PopupCloser) {
    closer.close(trigger.event_target());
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
    commands
        .entity(popup.owner)
        .insert(ExtensionPopupSizeProjection(ExtensionPopupSizeEvent {
            id: popup.extension_id.clone(),
            width: request.width.clamp(200.0, 360.0),
            height: request.height.max(80.0),
        }));
}
