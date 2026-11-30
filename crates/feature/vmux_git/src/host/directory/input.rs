use bevy::prelude::*;
use bevy_cef::prelude::{UiEventPlugin, UiInput};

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
        app.add_plugins(UiEventPlugin::<(
            GitDirectoryOpenRequest,
            GitDirectorySelectRequest,
            GitDirectoryNextRequest,
            GitDirectoryPreviousRequest,
            GitDirectoryAscendRequest,
            GitDirectoryDescendRequest,
            GitDirectoryActivateRequest,
            GitDirectoryParentRequest,
            GitDirectoryToggleHiddenRequest,
        )>::default())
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

fn open_request(trigger: On<UiInput<GitDirectoryOpenRequest>>, mut commands: Commands) {
    commands.trigger(DirectoryLoad {
        webview: trigger.event().webview,
        path: trigger.event().payload.path.clone(),
        came_from: String::new(),
    });
}

fn select_request(
    trigger: On<UiInput<GitDirectorySelectRequest>>,
    mut navigation: Query<&mut GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let Ok(mut navigation) = navigation.get_mut(trigger.event().webview) else {
        return;
    };
    let Ok(index) = usize::try_from(trigger.event().payload.index) else {
        return;
    };
    let preview = navigation.select(index);
    let mut entity = commands.entity(trigger.event().webview);
    entity.remove::<(PendingDirectoryPreview, DirectoryPreviewTask)>();
    if let Some(preview) = preview {
        entity.insert(preview);
    }
}

fn next_request(
    trigger: On<UiInput<GitDirectoryNextRequest>>,
    mut navigation: Query<&mut GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let Ok(mut navigation) = navigation.get_mut(trigger.event().webview) else {
        return;
    };
    let next = navigation.selected.saturating_add(1);
    let preview = navigation.select(next);
    let mut entity = commands.entity(trigger.event().webview);
    entity.remove::<(PendingDirectoryPreview, DirectoryPreviewTask)>();
    if let Some(preview) = preview {
        entity.insert(preview);
    }
}

fn previous_request(
    trigger: On<UiInput<GitDirectoryPreviousRequest>>,
    mut navigation: Query<&mut GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let Ok(mut navigation) = navigation.get_mut(trigger.event().webview) else {
        return;
    };
    let previous = navigation.selected.saturating_sub(1);
    let preview = navigation.select(previous);
    let mut entity = commands.entity(trigger.event().webview);
    entity.remove::<(PendingDirectoryPreview, DirectoryPreviewTask)>();
    if let Some(preview) = preview {
        entity.insert(preview);
    }
}

fn ascend_request(
    trigger: On<UiInput<GitDirectoryAscendRequest>>,
    navigation: Query<&GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let Ok(navigation) = navigation.get(trigger.event().webview) else {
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
        webview: trigger.event().webview,
        path: path.to_string_lossy().into_owned(),
        came_from: trigger.event().payload.target.clone(),
    });
}

fn descend_request(
    trigger: On<UiInput<GitDirectoryDescendRequest>>,
    navigation: Query<&GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let Ok(navigation) = navigation.get(trigger.event().webview) else {
        return;
    };
    let Some(entry) = navigation.selected_entry().filter(|entry| entry.is_dir) else {
        return;
    };
    commands.trigger(DirectoryLoad {
        webview: trigger.event().webview,
        path: entry.path.clone(),
        came_from: trigger.event().payload.target.clone(),
    });
}

fn activate_request(
    trigger: On<UiInput<GitDirectoryActivateRequest>>,
    navigation: Query<&GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let Ok(navigation) = navigation.get(trigger.event().webview) else {
        return;
    };
    let Some(entry) = navigation.selected_entry().filter(|entry| entry.is_dir) else {
        return;
    };
    commands.trigger(DirectoryLoad {
        webview: trigger.event().webview,
        path: entry.path.clone(),
        came_from: String::new(),
    });
}

fn parent_request(
    trigger: On<UiInput<GitDirectoryParentRequest>>,
    navigation: Query<&GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let Ok(navigation) = navigation.get(trigger.event().webview) else {
        return;
    };
    let Some(current) = navigation.current.as_ref() else {
        return;
    };
    let Some(parent) = current.parent_path.as_ref() else {
        return;
    };
    commands.trigger(DirectoryLoad {
        webview: trigger.event().webview,
        path: parent.to_string_lossy().into_owned(),
        came_from: current.path.to_string_lossy().into_owned(),
    });
}

fn toggle_hidden(
    trigger: On<UiInput<GitDirectoryToggleHiddenRequest>>,
    mut navigation: Query<&mut GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let Ok(mut navigation) = navigation.get_mut(trigger.event().webview) else {
        return;
    };
    navigation.show_hidden = !navigation.show_hidden;
    let selected = navigation.selected;
    let preview = navigation.select(selected);
    let mut entity = commands.entity(trigger.event().webview);
    entity.remove::<(PendingDirectoryPreview, DirectoryPreviewTask)>();
    if let Some(preview) = preview {
        entity.insert(preview);
    }
}
