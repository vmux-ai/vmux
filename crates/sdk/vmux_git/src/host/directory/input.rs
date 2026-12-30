use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    DirectoryActivateRequest, DirectoryAscendRequest, DirectoryDescendRequest,
    DirectoryNextRequest, DirectoryOpenRequest, DirectoryParentRequest, DirectoryPreviousRequest,
    DirectorySelectRequest, DirectoryToggleHiddenRequest,
};

use super::tasks::{DirectoryPreviewTask, PendingDirectoryPreview};
use super::{DirectoryLoad, GitDirectoryNavigation};

pub(super) struct DirectoryInputPlugin;

impl Plugin for DirectoryInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            DirectoryOpenRequest,
            DirectorySelectRequest,
            DirectoryNextRequest,
            DirectoryPreviousRequest,
            DirectoryAscendRequest,
            DirectoryDescendRequest,
            DirectoryActivateRequest,
            DirectoryParentRequest,
            DirectoryToggleHiddenRequest,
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

struct SelectDirectoryIndex {
    page: Entity,
    index: usize,
}

impl Command for SelectDirectoryIndex {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut navigation) = world.get_mut::<GitDirectoryNavigation>(self.page) else {
            return;
        };
        let entries = navigation
            .current
            .as_ref()
            .map(|current| {
                current
                    .entries
                    .iter()
                    .filter(|entry| navigation.show_hidden || !entry.name.starts_with('.'))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        navigation.selected = self.index.min(entries.len().saturating_sub(1));
        navigation.preview = None;
        navigation.preview_revision = navigation.preview_revision.wrapping_add(1).max(1);
        let preview = entries
            .get(navigation.selected)
            .filter(|entry| entry.is_dir)
            .map(|entry| PendingDirectoryPreview {
                revision: navigation.preview_revision,
                path: PathBuf::from(&entry.path),
            });
        let Ok(mut entity) = world.get_entity_mut(self.page) else {
            return;
        };
        entity.remove::<(PendingDirectoryPreview, DirectoryPreviewTask)>();
        if let Some(preview) = preview {
            entity.insert(preview);
        }
    }
}

fn open_request(trigger: On<UiEvent<DirectoryOpenRequest>>, mut commands: Commands) {
    commands.trigger(DirectoryLoad {
        webview: trigger.event().page,
        path: trigger.event().payload.path.clone(),
        came_from: String::new(),
    });
}

fn select_request(trigger: On<UiEvent<DirectorySelectRequest>>, mut commands: Commands) {
    let Ok(index) = usize::try_from(trigger.event().payload.index) else {
        return;
    };
    commands.queue(SelectDirectoryIndex {
        page: trigger.event().page,
        index,
    });
}

fn next_request(
    trigger: On<UiEvent<DirectoryNextRequest>>,
    navigation: Query<&GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(navigation) = navigation.get(page) else {
        return;
    };
    commands.queue(SelectDirectoryIndex {
        page,
        index: navigation.selected.saturating_add(1),
    });
}

fn previous_request(
    trigger: On<UiEvent<DirectoryPreviousRequest>>,
    navigation: Query<&GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(navigation) = navigation.get(page) else {
        return;
    };
    commands.queue(SelectDirectoryIndex {
        page,
        index: navigation.selected.saturating_sub(1),
    });
}

fn ascend_request(
    trigger: On<UiEvent<DirectoryAscendRequest>>,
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
    trigger: On<UiEvent<DirectoryDescendRequest>>,
    navigation: Query<&GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(navigation) = navigation.get(page) else {
        return;
    };
    let Some(path) = navigation
        .current
        .as_ref()
        .and_then(|current| {
            current
                .entries
                .iter()
                .filter(|entry| navigation.show_hidden || !entry.name.starts_with('.'))
                .nth(navigation.selected)
        })
        .filter(|entry| entry.is_dir)
        .map(|entry| entry.path.clone())
    else {
        return;
    };
    commands.trigger(DirectoryLoad {
        webview: page,
        path,
        came_from: trigger.event().payload.target.clone(),
    });
}

fn activate_request(
    trigger: On<UiEvent<DirectoryActivateRequest>>,
    navigation: Query<&GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(navigation) = navigation.get(page) else {
        return;
    };
    let Some(path) = navigation
        .current
        .as_ref()
        .and_then(|current| {
            current
                .entries
                .iter()
                .filter(|entry| navigation.show_hidden || !entry.name.starts_with('.'))
                .nth(navigation.selected)
        })
        .filter(|entry| entry.is_dir)
        .map(|entry| entry.path.clone())
    else {
        return;
    };
    commands.trigger(DirectoryLoad {
        webview: page,
        path,
        came_from: String::new(),
    });
}

fn parent_request(
    trigger: On<UiEvent<DirectoryParentRequest>>,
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
    trigger: On<UiEvent<DirectoryToggleHiddenRequest>>,
    mut navigation: Query<&mut GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(mut navigation) = navigation.get_mut(page) else {
        return;
    };
    navigation.show_hidden = !navigation.show_hidden;
    commands.queue(SelectDirectoryIndex {
        page,
        index: navigation.selected,
    });
}
