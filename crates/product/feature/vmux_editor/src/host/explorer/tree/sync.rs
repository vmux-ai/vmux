use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use vmux_ecs::JobWake;
use vmux_ecs::event::*;

use super::{ExplorerDirLoadRequest, ExplorerDirLoadTask, ExplorerTreeActions, TreeDirtyReady};
use crate::host::editor::FileView;
use crate::host::explorer::panel::StackExplorerVisibility;
use crate::host::explorer::{
    ExplorerDirectory, ExplorerDirectoryEntries, ExplorerDirectoryExpanded,
    ExplorerDirectoryLoading, ExplorerDirsChanged, ExplorerPanelDefaults, ExplorerState,
    ExplorerTree, ExplorerTreeChanged, ExplorerTreeDirty, ExplorerTreeUsers, UsesExplorerTree,
};

pub(super) struct SyncPlugin;

impl Plugin for SyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                init_state,
                refresh_changed_dirs,
                start_dir_loads,
                drain_dir_loads,
                reveal_on_file_change,
                emit,
                prune_idle_trees,
            )
                .chain(),
        );
    }
}

fn init_state(
    mut query: Query<(
        Entity,
        &FileView,
        &mut ExplorerState,
        Option<&UsesExplorerTree>,
    )>,
    mut actions: ExplorerTreeActions,
) {
    for (entity, view, mut state, tree_of) in &mut query {
        let root = crate::host::directory::DirectoryPath(&view.path).project_root();
        if let Some(tree_of) = tree_of
            && let Ok((_, tree)) = actions.trees.get(tree_of.0)
            && super::super::ExplorerTreeOps(tree).answers_for(&root)
        {
            continue;
        }
        state.focus_path = None;
        let mut selected = None;
        for (tree_entity, tree) in &actions.trees {
            if super::super::ExplorerTreeOps(tree).answers_for(&root) {
                selected = Some(tree_entity);
                break;
            }
        }
        let tree_entity = match selected {
            Some(tree_entity) => {
                actions.ensure_and_load(tree_entity, &root, true, false);
                tree_entity
            }
            None => {
                let mut tree = ExplorerTree::new(root.clone());
                let generation = super::super::ExplorerTreeMut(&mut tree).next_generation();
                let tree_entity = actions.commands.spawn(tree).id();
                let dir_entity = actions
                    .commands
                    .spawn((
                        ChildOf(tree_entity),
                        ExplorerDirectory { path: root.clone() },
                        ExplorerDirectoryExpanded,
                        ExplorerDirectoryLoading { generation },
                    ))
                    .id();
                actions.commands.spawn(ExplorerDirLoadRequest {
                    tree: tree_entity,
                    directory: dir_entity,
                    path: root,
                    generation,
                });
                tree_entity
            }
        };
        actions
            .commands
            .entity(entity)
            .insert((UsesExplorerTree(tree_entity), ExplorerTreeDirty));
    }
}

fn refresh_changed_dirs(
    mut changes: MessageReader<ExplorerDirsChanged>,
    mut actions: ExplorerTreeActions,
) {
    let mut changed_dirs = std::collections::HashSet::new();
    for event in changes.read() {
        for dir in &event.0 {
            changed_dirs.insert(dir.clone());
        }
    }
    if changed_dirs.is_empty() {
        return;
    }
    let mut targets = Vec::new();
    for (_, parent, dir, _, entries, _) in &actions.directories {
        if entries.is_none() {
            continue;
        }
        let canonical = vmux_path::PathIdentity::resolve(&dir.path).into_path_buf();
        if changed_dirs.contains(&canonical) {
            targets.push((parent.parent(), dir.path.clone()));
        }
    }
    let mut notified = std::collections::HashSet::new();
    for (tree_entity, path) in targets {
        if actions.ensure_and_load(tree_entity, &path, false, true) && notified.insert(tree_entity)
        {
            actions.commands.trigger(ExplorerTreeChanged(tree_entity));
        }
    }
}

fn start_dir_loads(
    requests: Query<(Entity, &ExplorerDirLoadRequest), Added<ExplorerDirLoadRequest>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
    for (entity, request) in &requests {
        let path = request.path.clone();
        let wake = wake.clone();
        let task = IoTaskPool::get().spawn(async move {
            let entries = crate::host::directory::DirectoryPath(&path).read();
            if let Some(wake) = wake {
                vmux_ecs::JobWakeOps(&wake).wake();
            }
            entries
        });
        commands
            .entity(entity)
            .remove::<ExplorerDirLoadRequest>()
            .insert(ExplorerDirLoadTask {
                tree: request.tree,
                directory: request.directory,
                path: request.path.clone(),
                generation: request.generation,
                task,
            });
    }
}

fn drain_dir_loads(
    mut tasks: Query<(Entity, &mut ExplorerDirLoadTask)>,
    mut actions: ExplorerTreeActions,
    wake: Option<Res<JobWake>>,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (task_entity, mut pending) in &mut tasks {
        let Poll::Ready(entries) = Future::poll(Pin::new(&mut pending.task), &mut context) else {
            continue;
        };
        actions.commands.entity(task_entity).despawn();
        let Ok((_, parent, _, expanded, _, loading)) = actions.directories.get(pending.directory)
        else {
            continue;
        };
        if parent.parent() != pending.tree
            || loading.is_none_or(|state| state.generation != pending.generation)
        {
            continue;
        }
        let Ok((_, mut tree)) = actions.trees.get_mut(pending.tree) else {
            continue;
        };
        super::super::ExplorerTreeMut(&mut tree).use_now();
        let mut ahead = Vec::new();
        if expanded {
            for entry in &entries {
                if !entry.is_dir {
                    continue;
                }
                if ahead.len() == ExplorerTree::WARM_AHEAD {
                    break;
                }
                ahead.push(PathBuf::from(&entry.path));
            }
        }
        let _ = &pending.path;
        actions
            .commands
            .entity(pending.directory)
            .remove::<ExplorerDirectoryLoading>()
            .insert(ExplorerDirectoryEntries(entries));
        actions.commands.trigger(ExplorerTreeChanged(pending.tree));
        for dir in ahead {
            actions.ensure_and_load(pending.tree, &dir, false, false);
        }
    }
}

fn prune_idle_trees(
    mut closed: RemovedComponents<ExplorerState>,
    trees: Query<(Entity, &ExplorerTree, Option<&ExplorerTreeUsers>)>,
    mut commands: Commands,
) {
    if closed.read().count() == 0 {
        return;
    }
    let mut idle = Vec::new();
    for (entity, tree, views) in &trees {
        if views.is_none_or(|views| views.0.is_empty()) {
            idle.push((tree.used, entity));
        }
    }
    if idle.len() <= ExplorerTree::IDLE_CAPACITY {
        return;
    }
    idle.sort_by_key(|(used, _)| *used);
    let drop_count = idle.len() - ExplorerTree::IDLE_CAPACITY;
    for (_, entity) in idle.into_iter().take(drop_count) {
        commands.entity(entity).despawn();
    }
}

fn reveal_on_file_change(
    mut views: Query<(Entity, &FileView, &mut ExplorerState, &UsesExplorerTree), Changed<FileView>>,
    child_of: Query<&ChildOf>,
    visibility: Query<&StackExplorerVisibility>,
    panel: Single<&ExplorerPanelDefaults>,
    mut actions: ExplorerTreeActions,
) {
    for (entity, view, mut state, tree_of) in &mut views {
        let scope = child_of.get(entity).map(ChildOf::parent).unwrap_or(entity);
        let visible = visibility
            .get(scope)
            .map(|state| state.visible)
            .unwrap_or(panel.default_visible);
        if !visible {
            continue;
        }
        actions.reveal(entity, &view.path, &mut state, tree_of.0);
        actions.focus(entity, &view.path, ExplorerReveal::Followed, &mut state);
    }
}

fn emit(
    mut query: Query<(Entity, &FileView, &mut ExplorerState, &UsesExplorerTree), TreeDirtyReady>,
    mut actions: ExplorerTreeActions,
) {
    if !actions.browsers.available() {
        return;
    }
    for (entity, view, mut state, tree_of) in &mut query {
        if !actions.browsers.can_emit_to(&entity) {
            continue;
        }
        let Ok((_, tree)) = actions.trees.get(tree_of.0) else {
            continue;
        };
        let root = super::super::ExplorerTreeOps(tree).root().to_path_buf();
        let root_name = super::super::ExplorerTreeOps(tree).root_name();
        let rows = actions.rows(tree_of.0, &root);
        let root_loading = actions
            .find_directory(tree_of.0, &root)
            .is_some_and(|(_, _, _, loading)| loading);
        let focus_ready = state.focus_path.as_ref().is_some_and(|path| {
            path == &root || rows.iter().any(|row| Path::new(&row.path) == path)
        });
        let focus_path = if focus_ready {
            state.focus_path.take()
        } else {
            None
        };
        actions
            .commands
            .trigger(vmux_ecs::FileUiStateWrite::from_event(
                entity,
                &ExplorerTreeEvent {
                    root_name,
                    root_path: root.to_string_lossy().into_owned(),
                    current_path: view.path.to_string_lossy().into_owned(),
                    loading: root_loading,
                    rows,
                },
            ));
        if let Some(focus_path) = focus_path {
            actions.focus(entity, &focus_path, ExplorerReveal::Followed, &mut state);
        }
        actions
            .commands
            .entity(entity)
            .remove::<ExplorerTreeDirty>();
    }
}
