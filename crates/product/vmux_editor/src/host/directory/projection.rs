use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::task::Waker;
use vmux_cef::prelude::{Browsers, can_emit_to};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_contract::event::{
    FileBreadcrumbRequest, FileBreadcrumbState, FileDirEntry, FilePreviewRequest,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::{
    AsyncTask, TaskApply, TaskOutcome, TaskPlugin, TaskSet, TaskState, TaskToken, TaskWaker,
    UiEvent,
};

use super::{
    BreadcrumbPath, BreadcrumbReady, DirectoryPath, DirectorySelectionTarget,
    DirectoryStateSnapshot, FileDirectoryNavigation, VisibleDirEntries,
};
use crate::host::editor::FileView;
use crate::host::file_lifecycle::{EditorFileLoadedSet, FileDir};
use crate::host::media::FilePreviewLoad;
use crate::host::status::FileInitialMetaSent;
use vmux_api::media::{MediaKind, TypedMediaPath};

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(TaskPlugin::<FileBreadcrumbState>::default())
            .add_systems(
                Update,
                (
                    initialize.after(EditorFileLoadedSet),
                    publish.after(initialize),
                    cancel_breadcrumbs.before(TaskSet::of::<FileBreadcrumbState>()),
                    finish_breadcrumb.after(TaskSet::of::<FileBreadcrumbState>()),
                ),
            )
            .add_observer(breadcrumb)
            .add_observer(emit);
    }
}

fn initialize(
    mut directories: Populated<
        (
            Entity,
            &FileView,
            &FileDir,
            &mut FileDirectoryNavigation,
            Option<&DirectorySelectionTarget>,
        ),
        (Without<FileInitialMetaSent>, With<PageReady>),
    >,
    mut commands: Commands,
) {
    for (entity, file, directory, mut navigation, target) in &mut directories {
        let path_changed = navigation.path != file.path;
        navigation.path.clone_from(&file.path);
        let (parent_path, parent_entries): (String, Vec<FileDirEntry>) =
            From::from(DirectoryPath(&file.path));
        navigation.parent_path = PathBuf::from(parent_path);
        navigation.parent_entries = parent_entries;
        let visible =
            VisibleDirEntries::from((directory.entries.as_slice(), navigation.show_hidden)).0;
        if path_changed {
            navigation.selected = target
                .and_then(|target| visible.iter().position(|entry| entry.path == target.0))
                .unwrap_or(0);
        } else {
            navigation.selected = navigation.selected.min(visible.len().saturating_sub(1));
        }
        commands.entity(entity).remove::<DirectorySelectionTarget>();
    }
}

fn publish(
    directories: Populated<
        (
            Entity,
            &FileView,
            Ref<'static, FileDir>,
            Ref<'static, FileDirectoryNavigation>,
        ),
        With<PageReady>,
    >,
    If(browsers): If<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, file, directory, navigation) in &directories {
        if !directory.is_changed() && !navigation.is_changed() {
            continue;
        }
        if !can_emit_to(&browsers, &entity) {
            continue;
        }
        let state = DirectoryStateSnapshot::from((&*navigation, file, &*directory)).0;
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &state));
        commands.entity(entity).insert(FileInitialMetaSent);
        if let Some(entry) = state.entries.get(state.selected as usize) {
            commands.trigger(FilePreviewLoad {
                webview: entity,
                request: FilePreviewRequest {
                    path: entry.path.clone(),
                    thumb: false,
                },
                selected_only: true,
            });
        }
        for entry in &state.entries {
            if entry.is_dir
                || Option::<&str>::from(TypedMediaPath(MediaKind::Image, &entry.path)).is_none()
            {
                continue;
            }
            commands.trigger(FilePreviewLoad {
                webview: entity,
                request: FilePreviewRequest {
                    path: entry.path.clone(),
                    thumb: true,
                },
                selected_only: false,
            });
        }
    }
}

fn breadcrumb(
    trigger: On<UiEvent<FileBreadcrumbRequest>>,
    views: Query<&FileView>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(view) = views.get(entity) else {
        return;
    };
    let path = PathBuf::from(&trigger.event().payload.path);
    if !view.path.starts_with(&path) || !path.is_dir() {
        return;
    }
    let path_text = path.to_string_lossy().into_owned();
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        entity,
        &FileBreadcrumbState {
            path: path_text.clone(),
            entries: Vec::new(),
            pending: true,
        },
    ));
    let request_path = path_text.clone();
    let task = IoTaskPool::get().spawn(async move {
        FileBreadcrumbState {
            path: path_text,
            entries: Vec::try_from(DirectoryPath(&path)).unwrap_or_default(),
            pending: false,
        }
    });
    commands.entity(entity).insert((
        AsyncTask::from(task),
        TaskWaker::from((wake.as_deref()).map_or_else(
            || Waker::noop().clone(),
            |wake: &vmux_ecs::JobWake| wake.0.clone(),
        )),
        BreadcrumbPath(request_path),
    ));
}

fn cancel_breadcrumbs(tasks: Populated<(&FileView, &BreadcrumbPath, &TaskToken)>) {
    for (view, requested, token) in &tasks {
        if !view.path.starts_with(&requested.0) {
            let _ = token.state.compare_exchange(
                TaskState::ACTIVE,
                TaskState::CANCELED,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
    }
}

fn finish_breadcrumb(
    mut tasks: Populated<(
        Entity,
        &mut TaskOutcome<FileBreadcrumbState>,
        &BreadcrumbPath,
    )>,
    mut commands: Commands,
) {
    for (entity, mut completion, requested) in &mut tasks {
        let Some(result) = completion.value.take() else {
            continue;
        };
        let state = match result {
            Ok(state) => state,
            Err(_) => FileBreadcrumbState {
                path: requested.0.clone(),
                entries: Vec::new(),
                pending: false,
            },
        };
        commands.queue(TaskApply::from((
            entity,
            &*completion,
            BreadcrumbReady { entity, state },
        )));
    }
}

fn emit(
    request: On<BreadcrumbReady>,
    views: Query<&FileView>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let Ok(view) = views.get(request.entity) else {
        return;
    };
    if !view.path.starts_with(&request.state.path)
        || !browsers
            .as_deref()
            .is_some_and(|browsers| can_emit_to(browsers, &request.entity))
    {
        return;
    }
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        request.entity,
        &request.state,
    ));
}
