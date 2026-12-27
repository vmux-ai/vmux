use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use super::super::manager_page::popup;
use super::super::model::{
    ExtensionModel, ExtensionModelEvent as ModelEvent, ExtensionWindowId, ExtensionWindowSnapshot,
    VirtualWindowModelEvent,
};
use super::WINDOW_ID_NONE;
use super::{
    ExtensionWindowSequence, FIRST_VIRTUAL_WINDOW_ID, LastFocusedExtensionWindow,
    VirtualExtensionWindow, VirtualPopupUrl, VirtualWindowHost, VirtualWindowOwner,
    VirtualWindowSnapshot, VirtualWindowTabs, VirtualWindowUrls,
};

#[derive(SystemParam)]
pub(crate) struct PopupWindows<'w, 's> {
    sequence: Single<'w, 's, &'static mut ExtensionWindowSequence>,
    last_focused: Single<'w, 's, &'static mut LastFocusedExtensionWindow>,
    windows: Query<
        'w,
        's,
        (
            Entity,
            &'static ExtensionWindowId,
            &'static mut VirtualWindowSnapshot,
            Option<&'static VirtualWindowHost>,
            Option<&'static VirtualPopupUrl>,
            Option<&'static VirtualWindowOwner>,
        ),
        With<VirtualExtensionWindow>,
    >,
    events: MessageWriter<'w, ModelEvent>,
    virtual_events: MessageWriter<'w, VirtualWindowModelEvent>,
    commands: Commands<'w, 's>,
}

impl PopupWindows<'_, '_> {
    fn emit(&mut self, owner: Option<&str>, event: ModelEvent) {
        if let Some(owner) = owner {
            self.virtual_events.write(VirtualWindowModelEvent {
                owner: owner.to_string(),
                event,
            });
        } else {
            self.events.write(event);
        }
    }

    pub(crate) fn focus_popup(&mut self, id: i32) {
        let Some((_, _, snap, _, _, owner)) = self.windows.iter().find(|(_, wid, ..)| wid.0 == id)
        else {
            return;
        };
        let changed = self.last_focused.0 != Some(id) || !snap.focused;
        let owner = owner.map(|o| o.0.clone());
        for (_, wid, mut window, ..) in &mut self.windows {
            window.focused = wid.0 == id;
        }
        self.last_focused.0 = Some(id);
        if changed {
            self.emit(
                owner.as_deref(),
                ModelEvent::WindowFocusChanged { window_id: id },
            );
        }
    }

    pub(crate) fn register_popup(&mut self, url: String, host: &ExtensionWindowSnapshot) -> i32 {
        let id = self.sequence.0;
        self.sequence.0 = id.saturating_add(1).max(FIRST_VIRTUAL_WINDOW_ID);
        for (_, _, mut window, ..) in &mut self.windows {
            window.focused = false;
        }
        self.last_focused.0 = Some(id);
        let mut window = host.clone();
        (window.id, window.window_type, window.focused) = (id, "popup".into(), true);
        let owner = url::Url::parse(&url)
            .ok()
            .filter(|u| u.scheme() == "chrome-extension")
            .and_then(|u| u.host_str().map(str::to_string));
        let mut entity = self.commands.spawn((
            Name::new("Extension window"),
            VirtualExtensionWindow,
            ExtensionWindowId(id),
            VirtualWindowSnapshot::from(&window),
            VirtualWindowHost(host.id),
            VirtualWindowUrls(vec![url.clone()]),
            VirtualPopupUrl(url),
            VirtualWindowTabs::default(),
        ));
        if let Some(ext) = owner.as_deref() {
            entity.insert(VirtualWindowOwner(ext.to_string()));
        }
        self.emit(owner.as_deref(), ModelEvent::WindowCreated(window));
        self.emit(
            owner.as_deref(),
            ModelEvent::WindowFocusChanged { window_id: id },
        );
        id
    }

    pub(crate) fn dismiss_popup(&mut self, id: i32, model: &ExtensionModel) {
        let Some((entity, _, snap, host, _, owner)) =
            self.windows.iter().find(|(_, wid, ..)| wid.0 == id)
        else {
            return;
        };
        let (focused, host_id, owner) =
            (snap.focused, host.map(|h| h.0), owner.map(|o| o.0.clone()));
        self.commands.entity(entity).despawn();
        self.emit(
            owner.as_deref(),
            ModelEvent::WindowRemoved { window_id: id },
        );
        if focused {
            let fallback = host_id
                .filter(|id| model.windows.iter().any(|w| w.id == *id))
                .or_else(|| model.windows.iter().find(|w| w.focused).map(|w| w.id))
                .or_else(|| model.windows.first().map(|w| w.id))
                .unwrap_or(WINDOW_ID_NONE);
            self.last_focused.0 = (fallback >= 0).then_some(fallback);
            self.emit(
                owner.as_deref(),
                ModelEvent::WindowFocusChanged {
                    window_id: fallback,
                },
            );
        }
    }

    pub(crate) fn has_popup(&self, id: i32, extension_id: &str) -> bool {
        self.windows
            .iter()
            .find(|(_, wid, ..)| wid.0 == id)
            .is_some_and(|(_, _, snap, _, url, _)| {
                snap.window_type == "popup"
                    && url.is_some_and(|u| popup::PopupUrl(&u.0).owned_by(extension_id))
            })
    }
}
