use bevy::prelude::*;
use bevy_cef::prelude::{Browsers, HostWindow, JsEmitEventPlugin, UiEventPlugin};
use vmux_api::extension::{
    ExtRow, ExtensionPopupAnchor, ExtensionPopupBoundsRequest, ExtensionPopupCloseRequest,
    ExtensionPopupEvent, ExtensionPopupOpenRequest, ExtensionPopupSizeEvent,
};
use vmux_ecs::overlay::WindowOverlay;
use vmux_ecs::{KeyboardOwner, UiStateWrite};
use vmux_flex::prelude::Visibility;
use vmux_layout::{Browser, LayoutCef, state::LayoutUiState};

use super::super::model::{ExtensionModel, ExtensionPopup, ExtensionWindowId};
use super::super::windows::{VirtualWindows, WindowRequestSet};

mod input;
mod surface;
#[cfg(all(test, target_os = "macos"))]
mod tests;

pub(super) struct PopupPlugin;

impl Plugin for PopupPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenRequest>()
            .add_message::<CloseRequest>()
            .add_plugins((
                UiEventPlugin::<(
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
                (open, close, dispose).chain().after(WindowRequestSet),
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
struct PopupHost<'w, 's> {
    popups: Query<
        'w,
        's,
        (
            Entity,
            &'static ExtensionPopup,
            &'static vmux_ecs::PageMetadata,
            Option<&'static ExtensionWindowId>,
        ),
    >,
    layouts: Query<'w, 's, (Entity, Option<&'static HostWindow>), With<LayoutCef>>,
    host_windows: Query<'w, 's, &'static HostWindow>,
    native_windows: Query<'w, 's, (Entity, &'static Window, &'static ExtensionWindowId)>,
    catalog: crate::Catalog<'w, 's>,
    roots: Query<'w, 's, (Entity, &'static crate::ProfileId), With<crate::host::Binding>>,
    model: Single<'w, 's, &'static ExtensionModel>,
    virtual_windows: VirtualWindows<'w, 's>,
    browsers: NonSend<'w, Browsers>,
    commands: Commands<'w, 's>,
}

impl PopupHost<'_, '_> {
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

    fn show(
        &mut self,
        owner: Entity,
        entry: ExtRow,
        url: String,
        anchor: ExtensionPopupAnchor,
        window_id: Option<i32>,
    ) {
        if !PopupUrl(&url).owned_by(&entry.id) {
            return;
        }
        if let Some(id) = window_id
            && !self.virtual_windows.has_popup(id, &entry.id)
        {
            return;
        }
        let existing = self
            .popups
            .iter()
            .find_map(|(entity, popup, metadata, id)| {
                (popup.owner == owner && popup.extension_id == entry.id).then_some((
                    entity,
                    metadata.url.clone(),
                    id.map(|id| id.0),
                ))
            });
        let existing_id = existing
            .as_ref()
            .and_then(|(_, _, id)| id.filter(|id| self.virtual_windows.has_popup(*id, &entry.id)));
        let Some(id) = self.resolve_popup_window_id(owner, &url, window_id.or(existing_id)) else {
            return;
        };
        if let Some((entity, previous_url, previous_id)) = existing {
            self.attach_existing(
                entity,
                id,
                previous_id,
                &previous_url,
                url,
                window_id.is_some(),
            );
        } else if !self.spawn_popup(owner, &entry, &url, id) {
            return;
        }
        self.commands
            .trigger(UiStateWrite::<LayoutUiState>::from_event(
                owner,
                &ExtensionPopupEvent {
                    id: entry.id,
                    name: entry.name,
                    icon: entry.icon,
                    anchor,
                },
            ));
    }

    fn resolve_popup_window_id(
        &mut self,
        owner: Entity,
        url: &str,
        existing: Option<i32>,
    ) -> Option<i32> {
        if let Some(id) = existing {
            self.virtual_windows.focus_popup(id);
            return Some(id);
        }
        let (_, Some(host)) = self.layouts.get(owner).ok()? else {
            return None;
        };
        let (_, _, id) = self.native_windows.get(host.0).ok()?;
        let window = self.model.windows.iter().find(|window| window.id == id.0)?;
        Some(self.virtual_windows.register_popup(url.to_string(), window))
    }

    fn attach_existing(
        &mut self,
        entity: Entity,
        id: i32,
        previous_id: Option<i32>,
        previous_url: &str,
        url: String,
        explicit_window: bool,
    ) {
        if previous_id != Some(id)
            && let Some(previous_id) = previous_id
        {
            self.virtual_windows.dismiss_popup(previous_id, &self.model);
        }
        self.commands
            .entity(entity)
            .insert((ExtensionWindowId(id), KeyboardOwner));
        if explicit_window && previous_url != url {
            self.commands.trigger(bevy_cef::prelude::RequestNavigate {
                webview: entity,
                url,
            });
        } else if previous_id != Some(id) {
            self.browsers
                .execute_js(&entity, &format!("globalThis.__vmuxPopupWindowId = {id};"));
        }
    }

    fn spawn_popup(&mut self, owner: Entity, entry: &ExtRow, url: &str, id: i32) -> bool {
        self.close(owner);
        let Ok((_, host)) = self.layouts.get(owner) else {
            return false;
        };
        let mut entity = self
            .commands
            .spawn(Browser::new_with_title(url, &entry.name));
        entity.insert((
            Name::new(format!("Extension popup: {}", entry.name)),
            WindowOverlay,
            ExtensionPopup {
                owner,
                extension_id: entry.id.clone(),
            },
            ExtensionWindowId(id),
            vmux_browser::PopupWebview,
            Visibility::Hidden,
        ));
        if let Some(host) = host {
            entity.insert(HostWindow(host.0));
        }
        self.commands
            .trigger(UiStateWrite::<LayoutUiState>::from_event(
                owner,
                &ExtensionPopupSizeEvent {
                    id: entry.id.clone(),
                    width: 360.0,
                    height: 600.0,
                },
            ));
        true
    }

    fn retire(&mut self, entity: Entity, id: Option<i32>) {
        self.browsers.hide_child_window(&entity);
        self.commands.entity(entity).try_despawn();
        if let Some(id) = id {
            self.virtual_windows.dismiss_popup(id, &self.model);
        }
    }

    fn close(&mut self, owner: Entity) {
        let targets: Vec<_> = self
            .popups
            .iter()
            .filter_map(|(entity, popup, _, id)| {
                (popup.owner == owner).then_some((entity, id.map(|id| id.0)))
            })
            .collect();
        for (entity, id) in &targets {
            self.retire(*entity, *id);
        }
        if !targets.is_empty() {
            self.commands
                .trigger(UiStateWrite::<LayoutUiState>::from_event(
                    owner,
                    &ExtensionPopupEvent::default(),
                ));
        }
    }
}

fn open(mut requests: MessageReader<OpenRequest>, mut host: If<PopupHost>) {
    for request in requests.read() {
        host.commands.trigger(request.clone());
    }
}

fn show(request: On<OpenRequest>, mut host: If<PopupHost>) {
    let Some(entry) = host.entry(&request.extension_id) else {
        return;
    };
    let Some(owner) = host.owner_for_window(request.host_window_id) else {
        return;
    };
    let Some(anchor) = host.anchor(owner) else {
        return;
    };
    host.show(
        owner,
        entry,
        request.url.clone(),
        anchor,
        Some(request.window_id),
    );
}

fn close(mut requests: MessageReader<CloseRequest>, mut host: PopupHost) {
    for request in requests.read() {
        let mut targets = Vec::new();
        for (entity, popup, _, id) in &host.popups {
            if id.is_some_and(|id| id.0 == request.window_id) {
                targets.push((entity, popup.owner));
            }
        }
        for (entity, owner) in targets {
            host.retire(entity, Some(request.window_id));
            host.commands
                .trigger(UiStateWrite::<LayoutUiState>::from_event(
                    owner,
                    &ExtensionPopupEvent::default(),
                ));
        }
    }
}

fn dispose(mut host: PopupHost) {
    let mut targets = Vec::new();
    for (entity, popup, _, id) in &host.popups {
        if !host.layouts.contains(popup.owner) {
            targets.push((entity, id.map(|id| id.0)));
        }
    }
    for (entity, id) in targets {
        host.retire(entity, id);
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub(crate) struct ExtensionPopupBounds {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl ExtensionPopupBounds {
    fn from_request(request: &ExtensionPopupBoundsRequest) -> Option<Self> {
        if !request.left.is_finite()
            || !request.top.is_finite()
            || !request.width.is_finite()
            || !request.height.is_finite()
            || request.width <= 0.0
            || request.height <= 0.0
        {
            return None;
        }
        Some(Self {
            left: request.left,
            top: request.top,
            width: request.width,
            height: request.height,
        })
    }
}

#[derive(Component)]
pub(crate) struct ExtensionPopupPresented;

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
