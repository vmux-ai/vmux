use std::path::{Path, PathBuf};
use vmux_ecs::UiEvent;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::event::{
    FileDirectoryActivateRequest, FileDirectoryAscendRequest, FileDirectoryBackRequest,
    FileDirectoryDescendRequest, FileDirectoryNextRequest, FileDirectoryOpenRequest,
    FileDirectoryParentRequest, FileDirectoryPreviousRequest, FileDirectorySelectRequest,
    FileDirectoryToggleHiddenRequest,
};

use super::{
    DirectorySelectionTarget, FileBackDirectory, FileDirectoryNavigation, SelectedDirEntry,
    VisibleDirEntries,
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
    trigger: On<UiEvent<FileDirectorySelectRequest>>,
    directories: Query<&FileDir>,
    mut navigation: Query<&mut FileDirectoryNavigation>,
) {
    let entity = trigger.event().page;
    let Ok(directory) = directories.get(entity) else {
        return;
    };
    let Ok(mut navigation) = navigation.get_mut(entity) else {
        return;
    };
    let Ok(index) = usize::try_from(trigger.event().payload.index) else {
        return;
    };
    let visible = VisibleDirEntries::from((directory.entries.as_slice(), navigation.show_hidden)).0;
    navigation.selected = index.min(visible.len().saturating_sub(1));
}

fn next(
    trigger: On<UiEvent<FileDirectoryNextRequest>>,
    directories: Query<&FileDir>,
    mut navigation: Query<&mut FileDirectoryNavigation>,
) {
    let entity = trigger.event().page;
    let Ok(directory) = directories.get(entity) else {
        return;
    };
    let Ok(mut navigation) = navigation.get_mut(entity) else {
        return;
    };
    let len = VisibleDirEntries::from((directory.entries.as_slice(), navigation.show_hidden))
        .0
        .len();
    navigation.selected = (navigation.selected + 1).min(len.saturating_sub(1));
}

fn previous(
    trigger: On<UiEvent<FileDirectoryPreviousRequest>>,
    mut navigation: Query<&mut FileDirectoryNavigation>,
) {
    let Ok(mut navigation) = navigation.get_mut(trigger.event().page) else {
        return;
    };
    navigation.selected = navigation.selected.saturating_sub(1);
}

fn ascend(
    trigger: On<UiEvent<FileDirectoryAscendRequest>>,
    navigation: Query<&FileDirectoryNavigation>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(navigation) = navigation.get(entity) else {
        return;
    };
    if navigation.parent_path.as_os_str().is_empty() {
        return;
    }
    commands.entity(entity).insert(DirectorySelectionTarget(
        trigger.event().payload.target.clone(),
    ));
    commands.trigger(FileNavigateRequest {
        entity,
        path: navigation.parent_path.clone(),
        top_line: 0,
        page_url: None,
    });
}

fn descend(
    trigger: On<UiEvent<FileDirectoryDescendRequest>>,
    directories: Query<&FileDir>,
    navigation: Query<&FileDirectoryNavigation>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(directory) = directories.get(entity) else {
        return;
    };
    let Ok(navigation) = navigation.get(entity) else {
        return;
    };
    let Some(entry) = SelectedDirEntry::from((navigation, directory))
        .0
        .filter(|entry| entry.is_dir)
    else {
        return;
    };
    let path = PathBuf::from(&entry.path);
    commands.entity(entity).insert(DirectorySelectionTarget(
        trigger.event().payload.target.clone(),
    ));
    commands.trigger(FileNavigateRequest {
        entity,
        path,
        top_line: 0,
        page_url: None,
    });
}

fn activate(
    trigger: On<UiEvent<FileDirectoryActivateRequest>>,
    directories: Query<&FileDir>,
    views: Query<&FileView>,
    navigation: Query<&FileDirectoryNavigation>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(directory) = directories.get(entity) else {
        return;
    };
    let Ok(view) = views.get(entity) else {
        return;
    };
    let Ok(navigation) = navigation.get(entity) else {
        return;
    };
    let Some(entry) = SelectedDirEntry::from((navigation, directory)).0.cloned() else {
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
    commands.trigger(FileNavigateRequest {
        entity,
        path,
        top_line: 0,
        page_url: None,
    });
}

fn parent(
    trigger: On<UiEvent<FileDirectoryParentRequest>>,
    views: Query<&FileView>,
    navigation: Query<&FileDirectoryNavigation>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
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
    commands.trigger(FileNavigateRequest {
        entity,
        path: navigation.parent_path.clone(),
        top_line: 0,
        page_url: None,
    });
}

fn open(
    trigger: On<UiEvent<FileDirectoryOpenRequest>>,
    views: Query<&FileView>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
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
    commands.trigger(FileNavigateRequest {
        entity,
        path,
        top_line: 0,
        page_url: None,
    });
}

fn back(
    trigger: On<UiEvent<FileDirectoryBackRequest>>,
    back: Query<&FileBackDirectory>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(back) = back.get(entity) else {
        return;
    };
    commands
        .entity(entity)
        .insert(DirectorySelectionTarget(back.select.clone()));
    commands.trigger(FileNavigateRequest {
        entity,
        path: back.path.clone(),
        top_line: 0,
        page_url: None,
    });
}

fn toggle_hidden(
    trigger: On<UiEvent<FileDirectoryToggleHiddenRequest>>,
    directories: Query<&FileDir>,
    mut navigation: Query<&mut FileDirectoryNavigation>,
) {
    let entity = trigger.event().page;
    let Ok(directory) = directories.get(entity) else {
        return;
    };
    let Ok(mut navigation) = navigation.get_mut(entity) else {
        return;
    };
    navigation.show_hidden = !navigation.show_hidden;
    let visible = VisibleDirEntries::from((directory.entries.as_slice(), navigation.show_hidden)).0;
    navigation.selected = navigation.selected.min(visible.len().saturating_sub(1));
}
