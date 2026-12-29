use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::prelude::*;
use vmux_api::extension::{
    ExtensionPopupAnchor, ExtensionPopupBoundsRequest, ExtensionPopupCloseRequest,
    ExtensionPopupOpenRequest,
};
#[cfg(all(test, target_os = "macos"))]
use vmux_cef::prelude::Browsers;
use vmux_cef::prelude::{HostWindow, JsEmitEventPlugin};
use vmux_contract::browser::PopupBounds as ExtensionPopupBounds;
use vmux_contract::layout::surface::LayoutCef;
use vmux_ecs::UiIpcEventPlugin;

use crate::{CatalogSnapshot, ProfileId, ProjectedExtensionsUiState};

use super::super::Binding;
use super::super::model::{ExtensionModel, ExtensionPopup, ExtensionWindowId};
use super::super::windows::WindowRequestSet;
use lifecycle::{RetirePopup, ShowPopup};

mod input;
mod lifecycle;
mod surface;
#[cfg(all(test, target_os = "macos"))]
mod tests;

pub(super) struct PopupPlugin;

impl Plugin for PopupPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenRequest>()
            .add_message::<CloseRequest>()
            .add_plugins((
                UiIpcEventPlugin::<(
                    ExtensionPopupOpenRequest,
                    ExtensionPopupBoundsRequest,
                    ExtensionPopupCloseRequest,
                )>::default(),
                JsEmitEventPlugin::<ExtensionPopupSizeRequest>::default(),
                JsEmitEventPlugin::<DismissRequest>::default(),
                input::InputPlugin,
                surface::SurfacePlugin,
                lifecycle::PopupLifecyclePlugin,
            ))
            .add_observer(show)
            .add_systems(
                Update,
                (
                    open,
                    close,
                    dispose.run_if(any_with_component::<ExtensionPopup>),
                )
                    .chain()
                    .after(WindowRequestSet),
            );
    }
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq)]
pub(crate) struct OpenRequest {
    pub(crate) extension_id: String,
    pub(crate) url: String,
    pub(crate) window_id: i32,
    pub(crate) host_window_id: Option<i32>,
}

pub(crate) struct PopupUrl<'a>(pub(crate) &'a str, pub(crate) &'a str);

impl From<PopupUrl<'_>> for bool {
    fn from(PopupUrl(url, extension_id): PopupUrl<'_>) -> Self {
        let Ok(url) = url::Url::parse(url) else {
            return false;
        };
        url.scheme() == "chrome-extension" && url.host_str() == Some(extension_id)
    }
}

#[derive(Message, Clone, Copy, Debug)]
pub(crate) struct CloseRequest {
    pub(crate) window_id: i32,
}

fn open(mut requests: PopulatedMessageReader<OpenRequest>, mut commands: Commands) {
    for request in requests.read() {
        commands.trigger(request.clone());
    }
}

fn show(
    request: On<OpenRequest>,
    layouts: Query<(Entity, Option<&HostWindow>), With<LayoutCef>>,
    native_windows: Query<(Entity, &Window, &ExtensionWindowId)>,
    roots: Query<(&ProfileId, &CatalogSnapshot), With<Binding>>,
    If(model): If<Single<&ExtensionModel>>,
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
        .find(|entry| entry.id == request.extension_id && entry.enabled && !entry.needs_approval)
    else {
        return;
    };
    let Some(window_id) = request.host_window_id.or_else(|| {
        model
            .windows
            .iter()
            .find(|window| window.focused)
            .or_else(|| model.windows.first())
            .map(|window| window.id)
    }) else {
        return;
    };
    let Some(window_entity) = native_windows
        .iter()
        .find_map(|(entity, _, id)| (id.0 == window_id).then_some(entity))
    else {
        return;
    };
    let Some(owner) = layouts
        .iter()
        .find_map(|(layout, host)| host.is_some_and(|h| h.0 == window_entity).then_some(layout))
    else {
        return;
    };
    let Ok((_, Some(host))) = layouts.get(owner) else {
        return;
    };
    let Ok((_, window, _)) = native_windows.get(host.0) else {
        return;
    };
    let anchor = ExtensionPopupAnchor {
        right: (window.resolution.width().round() as i32 - 12).max(48),
        bottom: 40,
    };
    commands.trigger(ShowPopup {
        owner,
        entry,
        url: request.url.clone(),
        anchor,
        window_id: Some(request.window_id),
    });
}

fn close(
    mut requests: PopulatedMessageReader<CloseRequest>,
    popups: Query<(Entity, &ExtensionPopup, Option<&ExtensionWindowId>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        for (entity, popup, id) in &popups {
            if id.is_some_and(|id| id.0 == request.window_id) {
                commands.trigger(RetirePopup {
                    entity,
                    window_id: Some(request.window_id),
                    clear_owner_projection: Some(popup.owner),
                });
            }
        }
    }
}

fn dispose(
    popups: Query<(Entity, &ExtensionPopup, Option<&ExtensionWindowId>)>,
    layouts: Query<(), With<LayoutCef>>,
    mut commands: Commands,
) {
    for (entity, popup, id) in &popups {
        if !layouts.contains(popup.owner) {
            commands.trigger(RetirePopup {
                entity,
                window_id: id.map(|id| id.0),
                clear_owner_projection: None,
            });
        }
    }
}

#[derive(serde::Deserialize)]
struct ExtensionPopupSizeRequest {
    channel: String,
    width: f32,
    height: f32,
}

#[derive(serde::Deserialize)]
struct DismissRequest {
    channel: String,
    window_id: i32,
}
