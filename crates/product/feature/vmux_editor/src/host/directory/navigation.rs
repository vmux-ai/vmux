use std::path::{Path, PathBuf};

use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::event::{
    FileDirectoryActivateRequest, FileDirectoryAscendRequest, FileDirectoryBackRequest,
    FileDirectoryDescendRequest, FileDirectoryNextRequest, FileDirectoryOpenRequest,
    FileDirectoryParentRequest, FileDirectoryPreviousRequest, FileDirectorySelectRequest,
    FileDirectoryToggleHiddenRequest,
};

use super::{
    DirectorySelectionTarget, FileBackDirectory, FileDirectoryNavigation,
    FileDirectoryNavigationOps,
};
use crate::host::editor::{FileNavigateRequest, FileView};
use crate::host::file_lifecycle::FileDir;

pub(super) struct NavigationPlugin;

impl Plugin for NavigationPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(select)
            .add_observer(next)
            .add_observer(previous)
            .add_observer(ascend)
            .add_observer(descend)
            .add_observer(activate)
            .add_observer(parent)
            .add_observer(open)
            .add_observer(back)
            .add_observer(toggle_hidden);
    }
}

fn select(
    trigger: On<UiInput<FileDirectorySelectRequest>>,
    directories: Query<&FileDir>,
    mut navigation: Query<&mut FileDirectoryNavigation>,
) {
    let entity = trigger.event().webview;
    let Ok(directory) = directories.get(entity) else {
        return;
    };
    let Ok(mut navigation) = navigation.get_mut(entity) else {
        return;
    };
    let Ok(index) = usize::try_from(trigger.event().payload.index) else {
        return;
    };
    let visible = FileDirectoryNavigationOps::visible(&directory.entries, navigation.show_hidden);
    navigation.selected = index.min(visible.len().saturating_sub(1));
}

fn next(
    trigger: On<UiInput<FileDirectoryNextRequest>>,
    directories: Query<&FileDir>,
    mut navigation: Query<&mut FileDirectoryNavigation>,
) {
    let entity = trigger.event().webview;
    let Ok(directory) = directories.get(entity) else {
        return;
    };
    let Ok(mut navigation) = navigation.get_mut(entity) else {
        return;
    };
    let len = FileDirectoryNavigationOps::visible(&directory.entries, navigation.show_hidden).len();
    navigation.selected = (navigation.selected + 1).min(len.saturating_sub(1));
}

fn previous(
    trigger: On<UiInput<FileDirectoryPreviousRequest>>,
    mut navigation: Query<&mut FileDirectoryNavigation>,
) {
    let Ok(mut navigation) = navigation.get_mut(trigger.event().webview) else {
        return;
    };
    navigation.selected = navigation.selected.saturating_sub(1);
}

fn ascend(
    trigger: On<UiInput<FileDirectoryAscendRequest>>,
    navigation: Query<&FileDirectoryNavigation>,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(navigation) = navigation.get(entity) else {
        return;
    };
    if navigation.parent_path.as_os_str().is_empty() {
        return;
    }
    commands.entity(entity).insert(DirectorySelectionTarget(
        trigger.event().payload.target.clone(),
    ));
    commands.trigger(FileNavigateRequest::new(
        entity,
        navigation.parent_path.clone(),
        0,
    ));
}

fn descend(
    trigger: On<UiInput<FileDirectoryDescendRequest>>,
    directories: Query<&FileDir>,
    navigation: Query<&FileDirectoryNavigation>,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(directory) = directories.get(entity) else {
        return;
    };
    let Ok(navigation) = navigation.get(entity) else {
        return;
    };
    let Some(entry) = FileDirectoryNavigationOps(navigation)
        .selected_entry(directory)
        .filter(|entry| entry.is_dir)
    else {
        return;
    };
    let path = PathBuf::from(&entry.path);
    commands.entity(entity).insert(DirectorySelectionTarget(
        trigger.event().payload.target.clone(),
    ));
    commands.trigger(FileNavigateRequest::new(entity, path, 0));
}

fn activate(
    trigger: On<UiInput<FileDirectoryActivateRequest>>,
    directories: Query<&FileDir>,
    views: Query<&FileView>,
    navigation: Query<&FileDirectoryNavigation>,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(directory) = directories.get(entity) else {
        return;
    };
    let Ok(view) = views.get(entity) else {
        return;
    };
    let Ok(navigation) = navigation.get(entity) else {
        return;
    };
    let Some(entry) = FileDirectoryNavigationOps(navigation)
        .selected_entry(directory)
        .cloned()
    else {
        return;
    };
    let path = PathBuf::from(&entry.path);
    if entry.is_dir {
        commands.entity(entity).remove::<DirectorySelectionTarget>();
    } else {
        commands.entity(entity).insert(FileBackDirectory {
            path: view.path.clone(),
            select: entry.path,
        });
    }
    commands.trigger(FileNavigateRequest::new(entity, path, 0));
}

fn parent(
    trigger: On<UiInput<FileDirectoryParentRequest>>,
    views: Query<&FileView>,
    navigation: Query<&FileDirectoryNavigation>,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(view) = views.get(entity) else {
        return;
    };
    let Ok(navigation) = navigation.get(entity) else {
        return;
    };
    if navigation.parent_path.as_os_str().is_empty() {
        return;
    }
    commands.entity(entity).insert(DirectorySelectionTarget(
        view.path.to_string_lossy().into_owned(),
    ));
    commands.trigger(FileNavigateRequest::new(
        entity,
        navigation.parent_path.clone(),
        0,
    ));
}

fn open(
    trigger: On<UiInput<FileDirectoryOpenRequest>>,
    views: Query<&FileView>,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(view) = views.get(entity) else {
        return;
    };
    let path = PathBuf::from(&trigger.event().payload.path);
    if path.is_dir() {
        commands.entity(entity).remove::<DirectorySelectionTarget>();
    } else {
        let back = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| view.path.clone());
        commands.entity(entity).insert(FileBackDirectory {
            path: back,
            select: path.to_string_lossy().into_owned(),
        });
    }
    commands.trigger(FileNavigateRequest::new(entity, path, 0));
}

fn back(
    trigger: On<UiInput<FileDirectoryBackRequest>>,
    back: Query<&FileBackDirectory>,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(back) = back.get(entity) else {
        return;
    };
    commands
        .entity(entity)
        .insert(DirectorySelectionTarget(back.select.clone()));
    commands.trigger(FileNavigateRequest::new(entity, back.path.clone(), 0));
}

fn toggle_hidden(
    trigger: On<UiInput<FileDirectoryToggleHiddenRequest>>,
    directories: Query<&FileDir>,
    mut navigation: Query<&mut FileDirectoryNavigation>,
) {
    let entity = trigger.event().webview;
    let Ok(directory) = directories.get(entity) else {
        return;
    };
    let Ok(mut navigation) = navigation.get_mut(entity) else {
        return;
    };
    navigation.show_hidden = !navigation.show_hidden;
    let visible = FileDirectoryNavigationOps::visible(&directory.entries, navigation.show_hidden);
    navigation.selected = navigation.selected.min(visible.len().saturating_sub(1));
}
