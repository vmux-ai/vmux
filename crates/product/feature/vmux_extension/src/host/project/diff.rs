use std::collections::HashMap;

use super::super::model::{ExtensionModel, ExtensionModelEvent};

pub(super) struct ExtensionModelDiff<'a>(pub(super) &'a ExtensionModel);

impl ExtensionModelDiff<'_> {
    pub(super) fn events(&self, current: &ExtensionModel) -> Vec<ExtensionModelEvent> {
        let old_windows = self
            .0
            .windows
            .iter()
            .map(|window| (window.id, window))
            .collect::<HashMap<_, _>>();
        let new_windows = current
            .windows
            .iter()
            .map(|window| (window.id, window))
            .collect::<HashMap<_, _>>();
        let old_tabs = self
            .0
            .tabs
            .iter()
            .map(|tab| (tab.id, tab))
            .collect::<HashMap<_, _>>();
        let new_tabs = current
            .tabs
            .iter()
            .map(|tab| (tab.id, tab))
            .collect::<HashMap<_, _>>();
        let mut events = Vec::new();
        for old in &self.0.windows {
            if !new_windows.contains_key(&old.id) {
                events.push(ExtensionModelEvent::WindowRemoved { window_id: old.id });
            }
        }
        for new in &current.windows {
            match old_windows.get(&new.id) {
                None => events.push(ExtensionModelEvent::WindowCreated(new.clone())),
                Some(old)
                    if old.left != new.left
                        || old.top != new.top
                        || old.width != new.width
                        || old.height != new.height =>
                {
                    events.push(ExtensionModelEvent::WindowBoundsChanged(new.clone()));
                }
                Some(_) => {}
            }
        }
        let old_focused = self
            .0
            .windows
            .iter()
            .find(|window| window.focused)
            .map_or(-1, |window| window.id);
        let new_focused = current
            .windows
            .iter()
            .find(|window| window.focused)
            .map_or(-1, |window| window.id);
        if old_focused != new_focused {
            events.push(ExtensionModelEvent::WindowFocusChanged {
                window_id: new_focused,
            });
        }
        for old in &self.0.tabs {
            if !new_tabs.contains_key(&old.id) {
                events.push(ExtensionModelEvent::TabRemoved {
                    tab_id: old.id,
                    window_id: old.window_id,
                });
            }
        }
        for new in &current.tabs {
            match old_tabs.get(&new.id) {
                None => events.push(ExtensionModelEvent::TabCreated(new.clone())),
                Some(old) if *old != new => events.push(ExtensionModelEvent::TabUpdated {
                    old: (*old).clone(),
                    new: new.clone(),
                }),
                Some(_) => {}
            }
            if new.active && !old_tabs.get(&new.id).is_some_and(|old| old.active) {
                events.push(ExtensionModelEvent::TabActivated {
                    tab_id: new.id,
                    window_id: new.window_id,
                });
            }
        }
        events
    }
}
