use std::collections::HashMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::Window;
use vmux_cef::prelude::HostWindow;
use vmux_contract::browser::PopupWebview;
use vmux_contract::layout::surface::Loading;
use vmux_contract::layout::window::FocusedWindow;
use vmux_ecs::PageMetadata;
use vmux_flex::prelude::Visibility;

use super::super::model::{
    ExtensionModel, ExtensionModelEvent, ExtensionPopup, ExtensionTabId, ExtensionTabSnapshot,
    ExtensionWindowId,
};
use super::{DraftExtensionModel, ProjectPhase, ProjectedModel};

pub(super) struct PopupProjectPlugin;

impl Plugin for PopupProjectPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            append_popup_projections.in_set(ProjectPhase::Popups),
        )
        .add_systems(PostUpdate, commit_model.in_set(ProjectPhase::Commit));
    }
}

fn append_popup_projections(
    mut drafts: PopulatedMessageReader<DraftExtensionModel>,
    focused_window: FocusedWindow,
    windows_query: Query<&ExtensionWindowId, With<Window>>,
    popups: Query<(&PageMetadata, &ExtensionTabId, &ExtensionWindowId), With<ExtensionPopup>>,
    browser_popups: Query<
        (
            &PageMetadata,
            &ExtensionTabId,
            &HostWindow,
            &Visibility,
            Has<Loading>,
        ),
        (With<PopupWebview>, Without<ExtensionPopup>),
    >,
    mut projected: MessageWriter<ProjectedModel>,
) {
    for DraftExtensionModel(draft) in drafts.read() {
        let mut windows = draft.windows.clone();
        let mut tabs = draft.tabs.clone();
        for (metadata, id, window_id) in &popups {
            tabs.push(ExtensionTabSnapshot {
                id: id.0,
                window_id: window_id.0,
                index: 0,
                active: false,
                highlighted: false,
                pinned: false,
                url: metadata.url.clone(),
                title: metadata.title.clone(),
                status: "complete".into(),
            });
        }
        for (metadata, id, host, visibility, loading) in &browser_popups {
            if *visibility == Visibility::Hidden
                || !(metadata.url.starts_with("https://") || metadata.url.starts_with("http://"))
            {
                continue;
            }
            let Ok(window_id) = windows_query.get(host.0) else {
                continue;
            };
            for tab in tabs.iter_mut() {
                if tab.window_id == window_id.0 {
                    tab.active = false;
                    tab.highlighted = false;
                }
            }
            if focused_window.entity() == Some(host.0) {
                for window in windows.iter_mut() {
                    window.focused = window.id == window_id.0;
                }
            }
            let index = tabs
                .iter()
                .filter(|tab| tab.window_id == window_id.0)
                .map(|tab| tab.index)
                .max()
                .map_or(0, |index| index.saturating_add(1));
            tabs.push(ExtensionTabSnapshot {
                id: id.0,
                window_id: window_id.0,
                index,
                active: true,
                highlighted: true,
                pinned: false,
                url: metadata.url.clone(),
                title: metadata.title.clone(),
                status: if loading { "loading" } else { "complete" }.into(),
            });
        }
        projected.write(ProjectedModel(ExtensionModel { windows, tabs }));
    }
}

fn commit_model(
    mut incoming: PopulatedMessageReader<ProjectedModel>,
    mut current: Single<&mut ExtensionModel>,
    mut events: MessageWriter<ExtensionModelEvent>,
) {
    for ProjectedModel(next) in incoming.read() {
        let old_windows: HashMap<_, _> = current.windows.iter().map(|w| (w.id, w)).collect();
        let new_windows: HashMap<_, _> = next.windows.iter().map(|w| (w.id, w)).collect();
        let old_tabs: HashMap<_, _> = current.tabs.iter().map(|t| (t.id, t)).collect();
        let new_tabs: HashMap<_, _> = next.tabs.iter().map(|t| (t.id, t)).collect();
        for old in &current.windows {
            if !new_windows.contains_key(&old.id) {
                events.write(ExtensionModelEvent::WindowRemoved { window_id: old.id });
            }
        }
        for new in &next.windows {
            match old_windows.get(&new.id) {
                None => {
                    events.write(ExtensionModelEvent::WindowCreated(new.clone()));
                }
                Some(old)
                    if (old.left, old.top, old.width, old.height)
                        != (new.left, new.top, new.width, new.height) =>
                {
                    events.write(ExtensionModelEvent::WindowBoundsChanged(new.clone()));
                }
                Some(_) => {}
            }
        }
        let old_focused = current
            .windows
            .iter()
            .find(|w| w.focused)
            .map_or(-1, |w| w.id);
        let new_focused = next.windows.iter().find(|w| w.focused).map_or(-1, |w| w.id);
        if old_focused != new_focused {
            events.write(ExtensionModelEvent::WindowFocusChanged {
                window_id: new_focused,
            });
        }
        for old in &current.tabs {
            if !new_tabs.contains_key(&old.id) {
                events.write(ExtensionModelEvent::TabRemoved {
                    tab_id: old.id,
                    window_id: old.window_id,
                });
            }
        }
        for new in &next.tabs {
            match old_tabs.get(&new.id) {
                None => {
                    events.write(ExtensionModelEvent::TabCreated(new.clone()));
                }
                Some(old) if *old != new => {
                    events.write(ExtensionModelEvent::TabUpdated {
                        old: (*old).clone(),
                        new: new.clone(),
                    });
                }
                Some(_) => {}
            }
            if new.active && !old_tabs.get(&new.id).is_some_and(|old| old.active) {
                events.write(ExtensionModelEvent::TabActivated {
                    tab_id: new.id,
                    window_id: new.window_id,
                });
            }
        }
        if **current != *next {
            **current = next.clone();
        }
    }
}
