use bevy::prelude::*;
use bevy_cef::prelude::HostWindow;
use bevy_cef::prelude::{
    ResolvedWebviewUri, WebviewOpaqueWindowedBackground, WebviewSize, WebviewSource,
    WebviewWindowed, WebviewWindowedNativeFocus,
};
use vmux_api::PageIcon;
use vmux_api::extension::{ExtRow, ExtensionPopupEvent, ExtensionPopupSizeEvent};
use vmux_contract::{FixedWindowOverlay, WindowOverlay};
use vmux_ecs::PageMetadata;
use vmux_ecs::layout::projection::{ExtensionPopupProjection, ExtensionPopupSizeProjection};
use vmux_ecs::layout::surface::Browser;
use vmux_flex::prelude::{Node, PositionType, Val, Visibility};

use super::super::super::model::{ExtensionPopup, ExtensionWindowId};
use super::PopupHost;

impl PopupHost<'_, '_> {
    pub(super) fn spawn_popup(
        &mut self,
        owner: Entity,
        entry: &ExtRow,
        url: &str,
        id: i32,
    ) -> bool {
        self.close(owner);
        let Ok((_, host)) = self.layouts.get(owner) else {
            return false;
        };
        let mut entity = self.commands.spawn((
            PopupBrowserBundle::from((url, entry.name.as_str())),
            Name::new(format!("Extension popup: {}", entry.name)),
            ExtensionPopup {
                owner,
                extension_id: entry.id.clone(),
            },
            ExtensionWindowId(id),
            vmux_browser::PopupWebview,
        ));
        if let Some(host) = host {
            entity.insert(HostWindow(host.0));
        }
        self.commands
            .entity(owner)
            .insert(ExtensionPopupSizeProjection(ExtensionPopupSizeEvent {
                id: entry.id.clone(),
                width: 360.0,
                height: 600.0,
            }));
        true
    }

    pub(super) fn retire(&mut self, entity: Entity, id: Option<i32>) {
        self.commands
            .trigger(vmux_browser::PopupHideRequest { webview: entity });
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
}

impl From<(&str, &str)> for PopupBrowserBundle {
    fn from((url, title): (&str, &str)) -> Self {
        Self {
            browser: Browser,
            overlay: WindowOverlay,
            fixed_overlay: FixedWindowOverlay,
            windowed: WebviewWindowed,
            native_focus: WebviewWindowedNativeFocus,
            opaque: WebviewOpaqueWindowedBackground,
            metadata: PageMetadata {
                title: title.to_string(),
                url: url.to_string(),
                icon: PageIcon::None,
                bg_color: None,
            },
            source: WebviewSource::new(url),
            resolved: ResolvedWebviewUri(url.to_string()),
            size: WebviewSize(Vec2::new(1280.0, 720.0)),
            transform: Transform::default(),
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..default()
            },
            visibility: Visibility::Hidden,
        }
    }
}
