use std::collections::{HashMap, HashSet};

use bevy::prelude::*;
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

#[allow(unknown_lints, vmux_ecs_ownership)]
pub(super) struct PageCandidate {
    pub(super) entity: Entity,
    pub(super) id: i32,
    pub(super) host_window: Option<Entity>,
    pub(super) activated_at: i64,
    pub(super) url: String,
    pub(super) title: String,
    pub(super) status: String,
}

#[allow(unknown_lints, vmux_ecs_ownership)]
pub(super) struct ProjectedTab {
    pub(super) entity: Entity,
    pub(super) activated_at: i64,
    pub(super) tab: ExtensionTabSnapshot,
}

impl From<(PageCandidate, i32, u32)> for ProjectedTab {
    fn from((page, window_id, index): (PageCandidate, i32, u32)) -> Self {
        Self {
            entity: page.entity,
            activated_at: page.activated_at,
            tab: ExtensionTabSnapshot {
                id: page.id,
                window_id,
                index,
                active: false,
                highlighted: false,
                pinned: false,
                url: page.url,
                title: page.title,
                status: page.status,
            },
        }
    }
}

impl PageCandidate {
    pub(super) fn visible_url(url: &str) -> bool {
        url.starts_with("http://")
            || url.starts_with("https://")
            || url.starts_with("chrome-extension://")
    }

    pub(super) fn title(
        metadata: &PageMetadata,
        identity: Option<&vmux_ecs::PageIdentity>,
    ) -> String {
        match identity.and_then(|identity| identity.title.as_deref()) {
            Some(title) if !title.is_empty() => title.to_string(),
            _ => metadata.title.clone(),
        }
    }
}

impl ProjectedTab {
    pub(super) fn select_active(
        previous: &ExtensionModel,
        focused_stack: Option<Entity>,
        projected: &mut [Self],
    ) {
        let mut selected = HashMap::<i32, i32>::new();
        if let Some(focused) = focused_stack
            && let Some(item) = projected.iter().find(|item| item.entity == focused)
        {
            selected.insert(item.tab.window_id, item.tab.id);
        }
        for previous_tab in previous.tabs.iter().filter(|tab| tab.active) {
            if selected.contains_key(&previous_tab.window_id) {
                continue;
            }
            if projected.iter().any(|item| item.tab.id == previous_tab.id) {
                selected.insert(previous_tab.window_id, previous_tab.id);
            }
        }
        let window_ids = projected
            .iter()
            .map(|item| item.tab.window_id)
            .collect::<HashSet<_>>();
        for window_id in window_ids {
            if selected.contains_key(&window_id) {
                continue;
            }
            if let Some(item) = projected
                .iter()
                .filter(|item| item.tab.window_id == window_id)
                .max_by_key(|item| item.activated_at)
            {
                selected.insert(window_id, item.tab.id);
            }
        }
        for item in projected {
            item.tab.active = selected.get(&item.tab.window_id) == Some(&item.tab.id);
            item.tab.highlighted = item.tab.active;
        }
    }
}
