use std::collections::HashMap;

use bevy::ecs::system::SystemParam;
use bevy::prelude::{MessageWriter, Single};

use super::super::model::{ExtensionModel, ExtensionModelEvent};

#[derive(SystemParam)]
pub(super) struct ModelDiffWriter<'w, 's> {
    current: Single<'w, 's, &'static mut ExtensionModel>,
    events: MessageWriter<'w, ExtensionModelEvent>,
}

impl ModelDiffWriter<'_, '_> {
    pub(super) fn previous(&self) -> ExtensionModel {
        (*self.current).clone()
    }

    pub(super) fn commit(&mut self, next: ExtensionModel) {
        let old_windows: HashMap<_, _> = self.current.windows.iter().map(|w| (w.id, w)).collect();
        let new_windows: HashMap<_, _> = next.windows.iter().map(|w| (w.id, w)).collect();
        let old_tabs: HashMap<_, _> = self.current.tabs.iter().map(|t| (t.id, t)).collect();
        let new_tabs: HashMap<_, _> = next.tabs.iter().map(|t| (t.id, t)).collect();
        for old in &self.current.windows {
            if !new_windows.contains_key(&old.id) {
                self.events
                    .write(ExtensionModelEvent::WindowRemoved { window_id: old.id });
            }
        }
        for new in &next.windows {
            match old_windows.get(&new.id) {
                None => {
                    self.events
                        .write(ExtensionModelEvent::WindowCreated(new.clone()));
                }
                Some(old)
                    if (old.left, old.top, old.width, old.height)
                        != (new.left, new.top, new.width, new.height) =>
                {
                    self.events
                        .write(ExtensionModelEvent::WindowBoundsChanged(new.clone()));
                }
                Some(_) => {}
            }
        }
        let old_focused = self
            .current
            .windows
            .iter()
            .find(|w| w.focused)
            .map_or(-1, |w| w.id);
        let new_focused = next.windows.iter().find(|w| w.focused).map_or(-1, |w| w.id);
        if old_focused != new_focused {
            self.events.write(ExtensionModelEvent::WindowFocusChanged {
                window_id: new_focused,
            });
        }
        for old in &self.current.tabs {
            if !new_tabs.contains_key(&old.id) {
                self.events.write(ExtensionModelEvent::TabRemoved {
                    tab_id: old.id,
                    window_id: old.window_id,
                });
            }
        }
        for new in &next.tabs {
            match old_tabs.get(&new.id) {
                None => {
                    self.events
                        .write(ExtensionModelEvent::TabCreated(new.clone()));
                }
                Some(old) if *old != new => {
                    self.events.write(ExtensionModelEvent::TabUpdated {
                        old: (*old).clone(),
                        new: new.clone(),
                    });
                }
                Some(_) => {}
            }
            if new.active && !old_tabs.get(&new.id).is_some_and(|old| old.active) {
                self.events.write(ExtensionModelEvent::TabActivated {
                    tab_id: new.id,
                    window_id: new.window_id,
                });
            }
        }
        if **self.current != next {
            **self.current = next;
        }
    }
}
