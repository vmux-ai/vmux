use bevy::prelude::*;
use vmux_api::extension::{ExtRow, ExtensionPopupEvent, ExtensionPopupSizeEvent};
use vmux_ecs::UiStateWrite;
use vmux_ecs::overlay::WindowOverlay;
use vmux_flex::prelude::Visibility;
use vmux_layout::{BrowserBundle, state::LayoutUiState};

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
        let mut bundle = BrowserBundle::with_title(url, &entry.name);
        bundle.visibility = Visibility::Hidden;
        let mut entity = self.commands.spawn((
            bundle,
            Name::new(format!("Extension popup: {}", entry.name)),
            WindowOverlay,
            vmux_ecs::FixedWindowOverlay,
            ExtensionPopup {
                owner,
                extension_id: entry.id.clone(),
            },
            ExtensionWindowId(id),
            vmux_browser::PopupWebview,
        ));
        if let Some(host) = host {
            entity.insert(bevy_cef::prelude::HostWindow(host.0));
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
                .trigger(UiStateWrite::<LayoutUiState>::from_event(
                    owner,
                    &ExtensionPopupEvent::default(),
                ));
        }
    }
}
