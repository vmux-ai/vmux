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

impl From<(&WindowCandidate, i32)> for ExtensionWindowSnapshot {
    fn from((window, id): (&WindowCandidate, i32)) -> Self {
        Self {
            id,
            focused: window.focused,
            left: window.left,
            top: window.top,
            width: window.width,
            height: window.height,
            incognito: false,
            window_type: "normal".into(),
            state: "normal".into(),
            always_on_top: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PageCandidate<'a> {
    pub(super) id: i32,
    pub(super) url: &'a str,
    pub(super) title: &'a str,
    pub(super) status: &'static str,
}

pub(super) struct VisiblePageUrl<'a>(pub(super) &'a str);

impl From<VisiblePageUrl<'_>> for bool {
    fn from(VisiblePageUrl(url): VisiblePageUrl<'_>) -> Self {
        url.starts_with("http://")
            || url.starts_with("https://")
            || url.starts_with("chrome-extension://")
    }
}

pub(super) struct PageTitle<'a>(pub(super) &'a str);

impl<'a> From<(&'a PageMetadata, Option<&'a vmux_ecs::PageIdentity>)> for PageTitle<'a> {
    fn from((metadata, identity): (&'a PageMetadata, Option<&'a vmux_ecs::PageIdentity>)) -> Self {
        Self(
            match identity.and_then(|identity| identity.title.as_deref()) {
                Some(title) if !title.is_empty() => title,
                _ => metadata.title.as_str(),
            },
        )
    }
}

impl From<(PageCandidate<'_>, i32, u32)> for ExtensionTabSnapshot {
    fn from((candidate, window_id, index): (PageCandidate<'_>, i32, u32)) -> Self {
        Self {
            id: candidate.id,
            window_id,
            index,
            active: false,
            highlighted: false,
            pinned: false,
            url: candidate.url.to_string(),
            title: candidate.title.to_string(),
            status: candidate.status.to_string(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ProjectedTab {
    pub(super) entity: Entity,
    pub(super) window_id: i32,
    pub(super) tab_id: i32,
    pub(super) activated_at: i64,
}

pub(super) struct ActiveTabSelection<'a> {
    pub(super) previous: &'a ExtensionModel,
    pub(super) focused_stack: Option<Entity>,
    pub(super) projected: &'a [ProjectedTab],
    pub(super) tabs: &'a mut [ExtensionTabSnapshot],
}

impl From<ActiveTabSelection<'_>> for () {
    fn from(selection: ActiveTabSelection<'_>) -> Self {
        let mut selected = HashMap::<i32, i32>::new();
        if let Some(focused) = selection.focused_stack
            && let Some(item) = selection
                .projected
                .iter()
                .find(|item| item.entity == focused)
        {
            selected.insert(item.window_id, item.tab_id);
        }
        for previous_tab in selection.previous.tabs.iter().filter(|tab| tab.active) {
            if selected.contains_key(&previous_tab.window_id) {
                continue;
            }
            if selection
                .projected
                .iter()
                .any(|item| item.tab_id == previous_tab.id)
            {
                selected.insert(previous_tab.window_id, previous_tab.id);
            }
        }
        let window_ids = selection
            .projected
            .iter()
            .map(|item| item.window_id)
            .collect::<HashSet<_>>();
        for window_id in window_ids {
            if selected.contains_key(&window_id) {
                continue;
            }
            if let Some(item) = selection
                .projected
                .iter()
                .filter(|item| item.window_id == window_id)
                .max_by_key(|item| item.activated_at)
            {
                selected.insert(window_id, item.tab_id);
            }
        }
        for tab in selection.tabs {
            tab.active = selected.get(&tab.window_id) == Some(&tab.id);
            tab.highlighted = tab.active;
        }
    }
}
