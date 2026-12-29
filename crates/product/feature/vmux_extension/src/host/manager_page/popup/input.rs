use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::extension::{
    ExtensionPopupBoundsRequest, ExtensionPopupCloseRequest, ExtensionPopupOpenRequest,
    ExtensionPopupSizeEvent,
};
use vmux_cef::prelude::{HostWindow, Receive};
use vmux_contract::layout::projection::ExtensionPopupSizeProjection;
use vmux_contract::layout::surface::LayoutCef;
use vmux_ecs::{KeyboardOwner, UiEvent};
use vmux_flex::prelude::Visibility;

use crate::{CatalogSnapshot, ProfileId, ProjectedExtensionsUiState};

use super::super::super::Binding;
use super::super::super::model::{ExtensionPopup, ExtensionWindowId};
use super::lifecycle::{CloseOwnerPopups, ShowPopup};
use super::{DismissRequest, ExtensionPopupBounds, ExtensionPopupSizeRequest};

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

fn dismiss(
    trigger: On<Receive<DismissRequest>>,
    popups: Query<(&ExtensionPopup, Option<&ExtensionWindowId>)>,
    mut commands: Commands,
) {
    if trigger.payload.channel != "vmux-extension-popup-close" {
        return;
    }
    let Ok((popup, id)) = popups.get(trigger.webview) else {
        return;
    };
    if id.is_none_or(|id| id.0 != trigger.payload.window_id) {
        return;
    }
    commands.trigger(CloseOwnerPopups { owner: popup.owner });
}

fn open_request(
    trigger: On<UiEvent<ExtensionPopupOpenRequest>>,
    layouts: Query<(Entity, Option<&HostWindow>), With<LayoutCef>>,
    host_windows: Query<&HostWindow>,
    roots: Query<(&ProfileId, &CatalogSnapshot), With<Binding>>,
    mut commands: Commands,
) {
    let Ok((profile, catalog)) = roots.single() else {
        return;
    };
    let Ok(index) = &catalog.index else {
        return;
    };
    let Some(entry) = ProjectedExtensionsUiState::from((index, profile.0.as_str(), &[][..]))
        .0
        .extensions
        .into_iter()
        .find(|entry| {
            entry.id == trigger.event().payload.id && entry.enabled && !entry.needs_approval
        })
    else {
        return;
    };
    let source = trigger.event_target();
    let owner = if layouts.contains(source) {
        Some(source)
    } else {
        host_windows.get(source).ok().and_then(|source_window| {
            layouts.iter().find_map(|(layout, host)| {
                (host.map(|h| h.0) == Some(source_window.0)).then_some(layout)
            })
        })
    };
    let Some(owner) = owner else {
        return;
    };
    let Some(popup) = &entry.popup else { return };
    let url = format!("chrome-extension://{}/{popup}", entry.id);
    commands.trigger(ShowPopup {
        owner,
        entry,
        url,
        anchor: trigger.event().payload.anchor,
        window_id: None,
    });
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

fn close_request(trigger: On<UiEvent<ExtensionPopupCloseRequest>>, mut commands: Commands) {
    commands.trigger(CloseOwnerPopups {
        owner: trigger.event_target(),
    });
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
