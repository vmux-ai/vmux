use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_transform::prelude::*;
use bevy_window::prelude::*;
use vmux_api::PageIcon;
use vmux_api::extension::{
    ExtRow, ExtensionPopupAnchor, ExtensionPopupEvent, ExtensionPopupSizeEvent,
};
use vmux_cef::prelude::{
    HostWindow, RequestNavigate, ResolvedWebviewUri, WebviewOpaqueWindowedBackground, WebviewSize,
    WebviewSource, WebviewWindowed, WebviewWindowedNativeFocus,
};
use vmux_contract::browser::{PopupHideRequest, PopupScriptRequest, PopupWebview};
use vmux_contract::layout::projection::{ExtensionPopupProjection, ExtensionPopupSizeProjection};
use vmux_contract::layout::surface::{Browser, LayoutCef};
use vmux_contract::{FixedWindowOverlay, WindowOverlay};
use vmux_ecs::{KeyboardOwner, PageMetadata};
use vmux_flex::prelude::{Node, PositionType, Val, Visibility};

use super::super::super::model::{ExtensionModel, ExtensionPopup, ExtensionWindowId};
use super::super::super::windows::PopupWindows;
use super::PopupUrl;

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct PopupCloser<'w, 's> {
    pub(super) popups: Query<
        'w,
        's,
        (
            Entity,
            &'static ExtensionPopup,
            &'static PageMetadata,
            Option<&'static ExtensionWindowId>,
        ),
    >,
    pub(super) layouts: Query<'w, 's, (Entity, Option<&'static HostWindow>), With<LayoutCef>>,
    model: Single<'w, 's, &'static ExtensionModel>,
    virtual_windows: PopupWindows<'w, 's>,
    pub(super) commands: Commands<'w, 's>,
}

impl PopupCloser<'_, '_> {
    pub(super) fn retire(&mut self, entity: Entity, id: Option<i32>) {
        self.commands.trigger(PopupHideRequest { webview: entity });
        self.commands.entity(entity).try_despawn();
        if let Some(id) = id {
            self.virtual_windows.dismiss_popup(id, &self.model);
        }
    }

    pub(super) fn close(&mut self, owner: Entity) {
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
                .entity(owner)
                .insert(ExtensionPopupProjection(ExtensionPopupEvent::default()));
        }
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct PopupLifecycle<'w, 's> {
    popups: Query<
        'w,
        's,
        (
            Entity,
            &'static ExtensionPopup,
            &'static PageMetadata,
            Option<&'static ExtensionWindowId>,
        ),
    >,
    layouts: Query<'w, 's, (Entity, Option<&'static HostWindow>), With<LayoutCef>>,
    native_windows: Query<'w, 's, (Entity, &'static Window, &'static ExtensionWindowId)>,
    model: Single<'w, 's, &'static ExtensionModel>,
    virtual_windows: PopupWindows<'w, 's>,
    commands: Commands<'w, 's>,
}

impl PopupLifecycle<'_, '_> {
    pub(super) fn show(
        &mut self,
        owner: Entity,
        entry: ExtRow,
        url: String,
        anchor: ExtensionPopupAnchor,
        window_id: Option<i32>,
    ) {
        let valid_window = window_id.is_none_or(|id| self.virtual_windows.has_popup(id, &entry.id));
        if !PopupUrl(&url).owned_by(&entry.id) || !valid_window {
            return;
        }
        let existing = self.popups.iter().find_map(|(e, p, m, id)| {
            (p.owner == owner && p.extension_id == entry.id).then_some((
                e,
                m.url.clone(),
                id.map(|i| i.0),
            ))
        });
        let existing_id = existing
            .as_ref()
            .and_then(|(_, _, id)| id.filter(|id| self.virtual_windows.has_popup(*id, &entry.id)));
        let Some(id) = self.resolve_window_id(owner, &url, window_id.or(existing_id)) else {
            return;
        };
        if let Some((entity, prev_url, prev_id)) = existing {
            if let Some(prev_id) = prev_id.filter(|&prev| prev != id) {
                self.virtual_windows.dismiss_popup(prev_id, &self.model);
            }
            self.commands
                .entity(entity)
                .insert((ExtensionWindowId(id), KeyboardOwner));
            if window_id.is_some() && prev_url != url {
                self.commands.trigger(RequestNavigate {
                    webview: entity,
                    url,
                });
            } else if prev_id != Some(id) {
                let script = format!("globalThis.__vmuxPopupWindowId = {id};");
                self.commands.trigger(PopupScriptRequest {
                    webview: entity,
                    script,
                });
            }
        } else if !self.spawn_popup(owner, &entry, &url, id) {
            return;
        }
        self.commands
            .entity(owner)
            .insert(ExtensionPopupProjection::from(PopupProjection(
                entry, anchor,
            )));
    }

    fn resolve_window_id(
        &mut self,
        owner: Entity,
        url: &str,
        existing: Option<i32>,
    ) -> Option<i32> {
        if let Some(id) = existing {
            self.virtual_windows.focus_popup(id);
            return Some(id);
        }
        let host = self.layouts.get(owner).ok()?.1?;
        let id = self.native_windows.get(host.0).ok()?.2.0;
        let window = self.model.windows.iter().find(|w| w.id == id)?;
        Some(self.virtual_windows.register_popup(url.to_string(), window))
    }

    fn spawn_popup(&mut self, owner: Entity, entry: &ExtRow, url: &str, id: i32) -> bool {
        for (entity, _, _, existing_id) in
            self.popups.iter().filter(|(_, p, _, _)| p.owner == owner)
        {
            self.commands.trigger(PopupHideRequest { webview: entity });
            self.commands.entity(entity).try_despawn();
            if let Some(existing_id) = existing_id {
                self.virtual_windows
                    .dismiss_popup(existing_id.0, &self.model);
            }
        }
        let Ok((_, host)) = self.layouts.get(owner) else {
            return false;
        };
        let mut entity = self
            .commands
            .spawn(PopupBrowserBundle::from((url, entry, owner, id)));
        if let Some(host) = host {
            entity.insert(HostWindow(host.0));
        }
        self.commands
            .entity(owner)
            .insert(ExtensionPopupSizeProjection::from(PopupSizeProjection(
                entry.id.clone(),
            )));
        true
    }
}

struct PopupProjection(ExtRow, ExtensionPopupAnchor);

impl From<PopupProjection> for ExtensionPopupProjection {
    fn from(PopupProjection(entry, anchor): PopupProjection) -> Self {
        Self(ExtensionPopupEvent {
            id: entry.id,
            name: entry.name,
            icon: entry.icon,
            anchor,
        })
    }
}

struct PopupSizeProjection(String);

impl From<PopupSizeProjection> for ExtensionPopupSizeProjection {
    fn from(PopupSizeProjection(id): PopupSizeProjection) -> Self {
        Self(ExtensionPopupSizeEvent {
            id,
            width: 360.0,
            height: 600.0,
        })
    }
}

#[derive(Bundle)]
struct PopupBrowserBundle {
    browser: Browser,
    overlay: WindowOverlay,
    fixed_overlay: FixedWindowOverlay,
    windowed: WebviewWindowed,
    native_focus: WebviewWindowedNativeFocus,
    opaque: WebviewOpaqueWindowedBackground,
    metadata: PageMetadata,
    source: WebviewSource,
    resolved: ResolvedWebviewUri,
    size: WebviewSize,
    transform: Transform,
    node: Node,
    visibility: Visibility,
    name: Name,
    popup: ExtensionPopup,
    window_id: ExtensionWindowId,
    popup_webview: PopupWebview,
}

impl From<(&str, &ExtRow, Entity, i32)> for PopupBrowserBundle {
    fn from((url, entry, owner, id): (&str, &ExtRow, Entity, i32)) -> Self {
        Self {
            browser: Browser,
            overlay: WindowOverlay,
            fixed_overlay: FixedWindowOverlay,
            windowed: WebviewWindowed,
            native_focus: WebviewWindowedNativeFocus,
            opaque: WebviewOpaqueWindowedBackground,
            metadata: PageMetadata {
                title: entry.name.clone(),
                url: url.to_string(),
                icon: PageIcon::None,
                bg_color: None,
            },
            source: WebviewSource::from(url),
            resolved: ResolvedWebviewUri(url.to_string()),
            size: WebviewSize(Vec2::new(1280.0, 720.0)),
            transform: Transform::default(),
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..Default::default()
            },
            visibility: Visibility::Hidden,
            name: Name::new(format!("Extension popup: {}", entry.name)),
            popup: ExtensionPopup {
                owner,
                extension_id: entry.id.clone(),
            },
            window_id: ExtensionWindowId(id),
            popup_webview: PopupWebview,
        }
    }
}
