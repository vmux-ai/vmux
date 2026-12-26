use bevy::prelude::*;
use vmux_api::extension::{
    ExtRow, ExtensionPopupAnchor, ExtensionPopupBoundsRequest, ExtensionPopupCloseRequest,
    ExtensionPopupEvent, ExtensionPopupOpenRequest,
};
use vmux_browser::PopupBounds as ExtensionPopupBounds;
#[cfg(all(test, target_os = "macos"))]
use vmux_cef::prelude::Browsers;
use vmux_cef::prelude::{HostWindow, JsEmitEventPlugin};
use vmux_ecs::UiIpcEventPlugin;
use vmux_ecs::layout::projection::ExtensionPopupProjection;
use vmux_ecs::layout::surface::LayoutCef;

use super::super::model::{ExtensionModel, ExtensionPopup, ExtensionWindowId};
use super::super::windows::WindowRequestSet;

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

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<vmux_browser::PopupWebviewsPlugin>(),
            "PopupPlugin requires vmux_browser::PopupWebviewsPlugin"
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

pub(crate) struct PopupUrl<'a>(pub(crate) &'a str);

impl PopupUrl<'_> {
    pub(crate) fn owned_by(&self, extension_id: &str) -> bool {
        let Ok(url) = url::Url::parse(self.0) else {
            return false;
        };
        url.scheme() == "chrome-extension" && url.host_str() == Some(extension_id)
    }
}

#[derive(Message, Clone, Copy, Debug)]
pub(crate) struct CloseRequest {
    pub(crate) window_id: i32,
}

#[derive(bevy::ecs::system::SystemParam)]
struct PopupLookup<'w, 's> {
    layouts: Query<'w, 's, (Entity, Option<&'static HostWindow>), With<LayoutCef>>,
    host_windows: Query<'w, 's, &'static HostWindow>,
    native_windows: Query<'w, 's, (Entity, &'static Window, &'static ExtensionWindowId)>,
    catalog: crate::Catalog<'w, 's>,
    roots: Query<'w, 's, (Entity, &'static crate::ProfileId), With<crate::host::Binding>>,
    model: Single<'w, 's, &'static ExtensionModel>,
}

impl PopupLookup<'_, '_> {
    fn entry(&self, id: &str) -> Option<ExtRow> {
        let (root, profile) = self.roots.single().ok()?;
        let index = self.catalog.snapshot(root).ok()?;
        crate::Catalog::project_ui_state(&index, &profile.0, &[])
            .extensions
            .into_iter()
            .find(|entry| entry.id == id && entry.enabled && !entry.needs_approval)
    }

    fn owner_for_surface(&self, source: Entity) -> Option<Entity> {
        if self.layouts.contains(source) {
            return Some(source);
        }
        let source_window = self.host_windows.get(source).ok()?.0;
        self.layouts
            .iter()
            .find_map(|(layout, host)| (host.map(|h| h.0) == Some(source_window)).then_some(layout))
    }

    fn owner_for_window(&self, window_id: Option<i32>) -> Option<Entity> {
        let id = window_id.or_else(|| {
            self.model
                .windows
                .iter()
                .find(|window| window.focused)
                .or_else(|| self.model.windows.first())
                .map(|window| window.id)
        })?;
        let entity = self
            .native_windows
            .iter()
            .find_map(|(entity, _, window_id)| (window_id.0 == id).then_some(entity))?;
        self.layouts
            .iter()
            .find_map(|(layout, host)| host.is_some_and(|host| host.0 == entity).then_some(layout))
    }

    fn anchor(&self, owner: Entity) -> Option<ExtensionPopupAnchor> {
        let (_, host) = self.layouts.get(owner).ok()?;
        let (_, window, _) = self.native_windows.get(host?.0).ok()?;
        Some(ExtensionPopupAnchor {
            right: (window.resolution.width().round() as i32 - 12).max(48),
            bottom: 40,
        })
    }
}

fn open(mut requests: PopulatedMessageReader<OpenRequest>, mut commands: Commands) {
    for request in requests.read() {
        commands.trigger(request.clone());
    }
}

fn show(
    request: On<OpenRequest>,
    lookup: If<PopupLookup>,
    mut lifecycle: If<lifecycle::PopupLifecycle>,
) {
    let Some(entry) = lookup.entry(&request.extension_id) else {
        return;
    };
    let Some(owner) = lookup.owner_for_window(request.host_window_id) else {
        return;
    };
    let Some(anchor) = lookup.anchor(owner) else {
        return;
    };
    lifecycle.show(
        owner,
        entry,
        request.url.clone(),
        anchor,
        Some(request.window_id),
    );
}

fn close(mut requests: PopulatedMessageReader<CloseRequest>, mut closer: lifecycle::PopupCloser) {
    for request in requests.read() {
        let mut targets = Vec::new();
        for (entity, popup, _, id) in &closer.popups {
            if id.is_some_and(|id| id.0 == request.window_id) {
                targets.push((entity, popup.owner));
            }
        }
        for (entity, owner) in targets {
            closer.retire(entity, Some(request.window_id));
            closer
                .commands
                .entity(owner)
                .insert(ExtensionPopupProjection(ExtensionPopupEvent::default()));
        }
    }
}

fn dispose(mut closer: lifecycle::PopupCloser) {
    let mut targets = Vec::new();
    for (entity, popup, _, id) in &closer.popups {
        if !closer.layouts.contains(popup.owner) {
            targets.push((entity, id.map(|id| id.0)));
        }
    }
    for (entity, id) in targets {
        closer.retire(entity, id);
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
