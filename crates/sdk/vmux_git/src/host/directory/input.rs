use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    GitDirectoryActivateRequest, GitDirectoryAscendRequest, GitDirectoryDescendRequest,
    GitDirectoryNextRequest, GitDirectoryOpenRequest, GitDirectoryParentRequest,
    GitDirectoryPreviousRequest, GitDirectorySelectRequest, GitDirectoryToggleHiddenRequest,
};

use super::tasks::{DirectoryPreviewTask, PendingDirectoryPreview};
use super::{DirectoryLoad, GitDirectoryNavigation};

pub(super) struct DirectoryInputPlugin;

impl Plugin for DirectoryInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            GitDirectoryOpenRequest,
            GitDirectorySelectRequest,
            GitDirectoryNextRequest,
            GitDirectoryPreviousRequest,
            GitDirectoryAscendRequest,
            GitDirectoryDescendRequest,
            GitDirectoryActivateRequest,
            GitDirectoryParentRequest,
            GitDirectoryToggleHiddenRequest,
        )>())
        .add_observer(open_request)
        .add_observer(select_request)
        .add_observer(next_request)
        .add_observer(previous_request)
        .add_observer(ascend_request)
        .add_observer(descend_request)
        .add_observer(activate_request)
        .add_observer(parent_request)
        .add_observer(toggle_hidden);
    }
}

#[derive(SystemParam)]
struct DirectorySelection<'w, 's> {
    navigation: Query<'w, 's, &'static mut GitDirectoryNavigation>,
    commands: Commands<'w, 's>,
}

impl DirectorySelection<'_, '_> {
    fn apply_index(&mut self, page: Entity, index: usize) {
        let Ok(mut navigation) = self.navigation.get_mut(page) else {
            return;
        };
        let entries = navigation
            .current
            .as_ref()
            .map(|current| current.visible_entries(navigation.show_hidden))
            .unwrap_or_default();
        navigation.selected = index.min(entries.len().saturating_sub(1));
        navigation.preview = None;
        navigation.preview_revision = navigation.preview_revision.wrapping_add(1).max(1);
        let preview = entries
            .get(navigation.selected)
            .filter(|entry| entry.is_dir)
            .map(|entry| PendingDirectoryPreview {
                revision: navigation.preview_revision,
                path: PathBuf::from(&entry.path),
            });
        let mut entity = self.commands.entity(page);
        entity.remove::<(PendingDirectoryPreview, DirectoryPreviewTask)>();
        if let Some(preview) = preview {
            entity.insert(preview);
        }
    }

    fn selected_directory(&self, page: Entity) -> Option<String> {
        let navigation = self.navigation.get(page).ok()?;
        navigation
            .current
            .as_ref()?
            .visible_entry(navigation.show_hidden, navigation.selected)
            .filter(|entry| entry.is_dir)
            .map(|entry| entry.path.clone())
    }
}

fn open_request(trigger: On<UiEvent<GitDirectoryOpenRequest>>, mut commands: Commands) {
    commands.trigger(DirectoryLoad {
        webview: trigger.event().page,
        path: trigger.event().payload.path.clone(),
        came_from: String::new(),
    });
}

fn select_request(
    trigger: On<UiEvent<GitDirectorySelectRequest>>,
    mut selection: DirectorySelection,
) {
    let Ok(index) = usize::try_from(trigger.event().payload.index) else {
        return;
    };
    selection.apply_index(trigger.event().page, index);
}

fn next_request(trigger: On<UiEvent<GitDirectoryNextRequest>>, mut selection: DirectorySelection) {
    let page = trigger.event().page;
    let Ok(navigation) = selection.navigation.get(page) else {
        return;
    };
    let next = navigation.selected.saturating_add(1);
    selection.apply_index(page, next);
}

fn previous_request(
    trigger: On<UiEvent<GitDirectoryPreviousRequest>>,
    mut selection: DirectorySelection,
) {
    let page = trigger.event().page;
    let Ok(navigation) = selection.navigation.get(page) else {
        return;
    };
    let previous = navigation.selected.saturating_sub(1);
    selection.apply_index(page, previous);
}

fn ascend_request(
    trigger: On<UiEvent<GitDirectoryAscendRequest>>,
    navigation: Query<&GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let Ok(navigation) = navigation.get(trigger.event().page) else {
        return;
    };
    let Some(path) = navigation
        .current
        .as_ref()
        .and_then(|current| current.parent_path.as_ref())
    else {
        return;
    };
    commands.trigger(DirectoryLoad {
        webview: trigger.event().page,
        path: path.to_string_lossy().into_owned(),
        came_from: trigger.event().payload.target.clone(),
    });
}

fn descend_request(
    trigger: On<UiEvent<GitDirectoryDescendRequest>>,
    mut selection: DirectorySelection,
) {
    let page = trigger.event().page;
    let Some(path) = selection.selected_directory(page) else {
        return;
    };
    selection.commands.trigger(DirectoryLoad {
        webview: page,
        path,
        came_from: trigger.event().payload.target.clone(),
    });
}

fn activate_request(
    trigger: On<UiEvent<GitDirectoryActivateRequest>>,
    mut selection: DirectorySelection,
) {
    let page = trigger.event().page;
    let Some(path) = selection.selected_directory(page) else {
        return;
    };
    selection.commands.trigger(DirectoryLoad {
        webview: page,
        path,
        came_from: String::new(),
    });
}

fn parent_request(
    trigger: On<UiEvent<GitDirectoryParentRequest>>,
    navigation: Query<&GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let Ok(navigation) = navigation.get(trigger.event().page) else {
        return;
    };
    let Some(current) = navigation.current.as_ref() else {
        return;
    };
    let Some(parent) = current.parent_path.as_ref() else {
        return;
    };
    commands.trigger(DirectoryLoad {
        webview: trigger.event().page,
        path: parent.to_string_lossy().into_owned(),
        came_from: current.path.to_string_lossy().into_owned(),
    });
}

fn toggle_hidden(
    trigger: On<UiEvent<GitDirectoryToggleHiddenRequest>>,
    mut selection: DirectorySelection,
) {
    let page = trigger.event().page;
    let Ok(mut navigation) = selection.navigation.get_mut(page) else {
        return;
    };
    navigation.show_hidden = !navigation.show_hidden;
    let selected = navigation.selected;
    selection.apply_index(page, selected);
}
