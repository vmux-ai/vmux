use std::collections::{HashMap, HashSet};

use bevy_ecs::prelude::*;
use vmux_ecs::PageMetadata;

use super::super::model::{ExtensionModel, ExtensionTabSnapshot, ExtensionWindowSnapshot};

#[derive(Clone, Copy)]
pub(super) struct WindowCandidate {
    pub(super) entity: Entity,
    pub(super) id: i32,
    pub(super) primary: bool,
    pub(super) focused: bool,
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) width: i32,
    pub(super) height: i32,
}

impl WindowCandidate {
    pub(super) fn snapshot(&self, id: i32) -> ExtensionWindowSnapshot {
        ExtensionWindowSnapshot {
            id,
            focused: self.focused,
            left: self.left,
            top: self.top,
            width: self.width,
            height: self.height,
            incognito: false,
            window_type: "normal".into(),
            state: "normal".into(),
            always_on_top: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PageCandidate<'a> {
    pub(super) entity: Entity,
    pub(super) id: i32,
    pub(super) host_window: Option<Entity>,
    pub(super) activated_at: i64,
    pub(super) url: &'a str,
    pub(super) title: &'a str,
    pub(super) status: &'static str,
}

#[derive(Clone, Copy)]
pub(super) struct ProjectedTab {
    pub(super) entity: Entity,
    pub(super) window_id: i32,
    pub(super) tab_id: i32,
    pub(super) activated_at: i64,
}

impl PageCandidate<'_> {
    pub(super) fn visible_url(url: &str) -> bool {
        url.starts_with("http://")
            || url.starts_with("https://")
            || url.starts_with("chrome-extension://")
    }

    pub(super) fn title<'a>(
        metadata: &'a PageMetadata,
        identity: Option<&'a vmux_ecs::PageIdentity>,
    ) -> &'a str {
        match identity.and_then(|identity| identity.title.as_deref()) {
            Some(title) if !title.is_empty() => title,
            _ => metadata.title.as_str(),
        }
    }

    pub(super) fn snapshot(self, window_id: i32, index: u32) -> ExtensionTabSnapshot {
        ExtensionTabSnapshot {
            id: self.id,
            window_id,
            index,
            active: false,
            highlighted: false,
            pinned: false,
            url: self.url.to_string(),
            title: self.title.to_string(),
            status: self.status.to_string(),
        }
    }
}

impl ProjectedTab {
    pub(super) fn select_active(
        previous: &ExtensionModel,
        focused_stack: Option<Entity>,
        projected: &[Self],
        tabs: &mut [ExtensionTabSnapshot],
    ) {
        let mut selected = HashMap::<i32, i32>::new();
        if let Some(focused) = focused_stack
            && let Some(item) = projected.iter().find(|item| item.entity == focused)
        {
            selected.insert(item.window_id, item.tab_id);
        }
        for previous_tab in previous.tabs.iter().filter(|tab| tab.active) {
            if selected.contains_key(&previous_tab.window_id) {
                continue;
            }
            if projected.iter().any(|item| item.tab_id == previous_tab.id) {
                selected.insert(previous_tab.window_id, previous_tab.id);
            }
        }
        let window_ids = projected
            .iter()
            .map(|item| item.window_id)
            .collect::<HashSet<_>>();
        for window_id in window_ids {
            if selected.contains_key(&window_id) {
                continue;
            }
            if let Some(item) = projected
                .iter()
                .filter(|item| item.window_id == window_id)
                .max_by_key(|item| item.activated_at)
            {
                selected.insert(window_id, item.tab_id);
            }
        }
        for tab in tabs {
            tab.active = selected.get(&tab.window_id) == Some(&tab.id);
            tab.highlighted = tab.active;
        }
    }
}
