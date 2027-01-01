use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::event::*;
use vmux_ecs::page::PageReady;
use vmux_ecs::time::Clock;
use vmux_ecs::{Dirty, JobWake, TaskPoll, UiPageReady};

use super::{EnsureTreeDir, ExplorerDirLoadTask, PendingExplorerDirLoad, RevealTreePath};
use crate::host::explorer::panel::StackExplorerVisibility;
use crate::host::explorer::{
    EXPLORER_TREE_IDLE_CAPACITY, EXPLORER_TREE_WARM_AHEAD, ExplorerDirectoryEntries,
    ExplorerDirectoryLoading, ExplorerFocusState, ExplorerPanelDefaults, ExplorerTree,
    ExplorerTreeChanged, ExplorerTreeTouched, ExplorerTreeUsers, TreeDirectory,
    TreeDirectoryExpanded, UsesExplorerTree,
};
use crate::storage::ExplorerStorage;

#[vmux_ecs::system_set]
enum TreeSyncStage {
    Prepare,
    Load,
    Publish,
}

pub(super) struct SyncPlugin;

impl Plugin for SyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(reset_sent)
            .configure_sets(
                Update,
                (
                    TreeSyncStage::Prepare,
                    TreeSyncStage::Load,
                    TreeSyncStage::Publish,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    (
                        ensure_focus_state,
                        init_state,
                        refresh_changed_dirs,
                        ApplyDeferred,
                    )
                        .chain()
                        .in_set(TreeSyncStage::Prepare),
                    (start_dir_loads, drain_dir_loads, ApplyDeferred)
                        .chain()
                        .in_set(TreeSyncStage::Load),
                    (reveal_on_file_change, emit, prune_idle_trees)
                        .chain()
                        .in_set(TreeSyncStage::Publish),
                ),
            );
    }
}

fn reset_sent(
    trigger: On<UiPageReady>,
    views: Query<(), With<ExplorerDocument>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    if views.contains(entity) {
        commands
            .entity(entity)
            .insert(Dirty::<ExplorerTree>::default());
    }
}

fn ensure_focus_state(
    documents: Populated<Entity, (With<ExplorerDocument>, Without<ExplorerFocusState>)>,
    mut commands: Commands,
) {
    for entity in &documents {
        commands
            .entity(entity)
            .insert(ExplorerFocusState::default());
    }
}

fn init_state(
    mut query: Populated<(
        Entity,
        &ExplorerDocument,
        &mut ExplorerFocusState,
        Option<&UsesExplorerTree>,
    )>,
    trees: Query<(Entity, &ExplorerTree)>,
    mut commands: Commands,
) {
    for (entity, view, mut state, tree_of) in &mut query {
        let root = PathBuf::from(ExplorerStorage(&view.path));
        if let Some(tree_of) = tree_of
            && let Ok((_, tree)) = trees.get(tree_of.0)
            && tree.root == root
        {
            continue;
        }
        state.focus_path = None;
        let mut selected = None;
        for (tree_entity, tree) in &trees {
            if tree.root == root {
                selected = Some(tree_entity);
                break;
            }
        }
        let tree_entity = match selected {
            Some(tree_entity) => {
                commands.trigger(EnsureTreeDir {
                    tree: tree_entity,
                    path: root,
                    expand: true,
                    force: false,
                    notify: false,
                });
                tree_entity
            }
            None => {
                let mut tree = ExplorerTree::from(root.clone());
                tree.generation = tree.generation.wrapping_add(1).max(1);
                let generation = tree.generation;
                let tree_entity = commands.spawn(tree).id();
                let dir_entity = commands
                    .spawn((
                        ChildOf(tree_entity),
                        TreeDirectory { path: root.clone() },
                        TreeDirectoryExpanded,
                        ExplorerDirectoryLoading { generation },
                    ))
                    .id();
                commands.spawn(PendingExplorerDirLoad {
                    tree: tree_entity,
                    directory: dir_entity,
                    path: root,
                    generation,
                });
                tree_entity
            }
        };
        commands.entity(entity).insert((
            UsesExplorerTree(tree_entity),
            Dirty::<ExplorerTree>::default(),
        ));
    }
}

fn refresh_changed_dirs(
    mut changes: PopulatedMessageReader<ExplorerDirsChanged>,
    directories: Query<(&ChildOf, &TreeDirectory), With<ExplorerDirectoryEntries>>,
    mut commands: Commands,
) {
    let mut changed_dirs = HashSet::new();
    for event in changes.read() {
        for dir in &event.0 {
            changed_dirs.insert(dir.clone());
        }
    }
    if changed_dirs.is_empty() {
        return;
    }
    for (parent, dir) in &directories {
        let canonical = PathBuf::from(vmux_path::PathIdentity::resolve(&dir.path));
        if changed_dirs.contains(&canonical) {
            commands.trigger(EnsureTreeDir {
                tree: parent.parent(),
                path: dir.path.clone(),
                expand: false,
                force: true,
                notify: true,
            });
        }
    }
}

fn start_dir_loads(
    requests: Query<(Entity, &PendingExplorerDirLoad), Added<PendingExplorerDirLoad>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
    for (entity, request) in &requests {
        let path = request.path.clone();
        let wake = wake.clone();
        let task = IoTaskPool::get().spawn(async move {
            let entries = Vec::from(ExplorerStorage(&path));
            if let Some(wake) = wake {
                wake.wake();
            }
            entries
        });
        commands
            .entity(entity)
            .remove::<PendingExplorerDirLoad>()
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
    mut trees: Query<&mut ExplorerTree>,
    directories: Query<(
        &ChildOf,
        Has<TreeDirectoryExpanded>,
        Option<&ExplorerDirectoryLoading>,
    )>,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (task_entity, mut pending) in &mut tasks {
        let Some(entries) = poll.poll(&mut pending.task) else {
            continue;
        };
        commands.entity(task_entity).despawn();
        let Ok((parent, expanded, loading)) = directories.get(pending.directory) else {
            continue;
        };
        if parent.parent() != pending.tree
            || loading.is_none_or(|state| state.generation != pending.generation)
        {
            continue;
        }
        let Ok(mut tree) = trees.get_mut(pending.tree) else {
            continue;
        };
        let _ = ExplorerTreeTouched::from((&mut *tree, clock.as_deref()));
        let mut ahead = Vec::new();
        if expanded {
            for entry in &entries {
                if !entry.is_dir {
                    continue;
                }
                if ahead.len() == EXPLORER_TREE_WARM_AHEAD {
                    break;
                }
                ahead.push(PathBuf::from(&entry.path));
            }
        }
        let _ = &pending.path;
        commands
            .entity(pending.directory)
            .remove::<ExplorerDirectoryLoading>()
            .insert(ExplorerDirectoryEntries(entries));
        commands.trigger(ExplorerTreeChanged(pending.tree));
        for dir in ahead {
            commands.trigger(EnsureTreeDir {
                tree: pending.tree,
                path: dir,
                expand: false,
                force: false,
                notify: false,
            });
        }
    }
}

fn prune_idle_trees(
    mut closed: RemovedComponents<ExplorerFocusState>,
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
    if idle.len() <= EXPLORER_TREE_IDLE_CAPACITY {
        return;
    }
    idle.sort_by_key(|(used, _)| *used);
    let drop_count = idle.len() - EXPLORER_TREE_IDLE_CAPACITY;
    for (_, entity) in idle.into_iter().take(drop_count) {
        commands.entity(entity).despawn();
    }
}

fn reveal_on_file_change(
    mut views: Query<
        (
            Entity,
            &ExplorerDocument,
            &mut ExplorerFocusState,
            &UsesExplorerTree,
        ),
        Changed<ExplorerDocument>,
    >,
    child_of: Query<&ChildOf>,
    visibility: Query<&StackExplorerVisibility>,
    panel: Single<&ExplorerPanelDefaults>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let browsers = browsers.as_deref();
    for (entity, view, mut state, tree_of) in &mut views {
        let scope = child_of.get(entity).map(ChildOf::parent).unwrap_or(entity);
        let visible = visibility
            .get(scope)
            .map(|state| state.visible)
            .unwrap_or(panel.default_visible);
        if !visible {
            continue;
        }
        commands.trigger(RevealTreePath {
            entity,
            tree: tree_of.0,
            path: view.path.clone(),
        });
        if browsers.is_some_and(|browsers| can_emit_to(browsers, &entity)) {
            state.focus_revision = state.focus_revision.wrapping_add(1).max(1);
            let effect = ExplorerFocusEvent {
                revision: state.focus_revision,
                path: view.path.to_string_lossy().into_owned(),
                reveal: ExplorerReveal::Followed,
            };
            commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &effect));
        }
    }
}

fn emit(
    mut query: Populated<
        (
            Entity,
            &ExplorerDocument,
            &mut ExplorerFocusState,
            &UsesExplorerTree,
        ),
        (With<Dirty<ExplorerTree>>, With<PageReady>),
    >,
    trees: Query<&ExplorerTree>,
    directories: Query<(
        &ChildOf,
        &TreeDirectory,
        Has<TreeDirectoryExpanded>,
        Option<&ExplorerDirectoryEntries>,
        Option<&ExplorerDirectoryLoading>,
    )>,
    If(browsers): If<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, view, mut state, tree_of) in &mut query {
        if !can_emit_to(&browsers, &entity) {
            continue;
        }
        let Ok(tree) = trees.get(tree_of.0) else {
            continue;
        };
        let root = tree.root.clone();
        let root_name = tree
            .root
            .file_name()
            .map(|name| name.to_string_lossy().to_uppercase())
            .unwrap_or_else(|| tree.root.to_string_lossy().to_uppercase());
        let rows = {
            let index: HashMap<&Path, (bool, bool, Option<&[FileDirEntry]>)> = directories
                .iter()
                .filter(|(parent, ..)| parent.parent() == tree_of.0)
                .map(|(_, dir, expanded, entries, loading)| {
                    (
                        dir.path.as_path(),
                        (expanded, loading.is_some(), entries.map(|e| e.0.as_slice())),
                    )
                })
                .collect();
            let mut rows = Vec::new();
            let mut stack: Vec<(&[FileDirEntry], usize, u16)> = Vec::new();
            if let Some((_, _, Some(root_entries))) = index.get(root.as_path()) {
                stack.push((*root_entries, 0, 0));
            }
            while let Some((entries, cursor, depth)) = stack.last_mut() {
                if *cursor >= entries.len() {
                    stack.pop();
                    continue;
                }
                let entry = &entries[*cursor];
                *cursor += 1;
                let path = Path::new(&entry.path);
                let (expanded, loading) = index
                    .get(path)
                    .map_or((false, false), |(e, l, _)| (entry.is_dir && *e, *l));
                rows.push(TreeRow {
                    name: entry.name.clone(),
                    path: entry.path.clone(),
                    depth: *depth,
                    is_dir: entry.is_dir,
                    expanded,
                    loading,
                });
                if expanded && let Some((_, _, Some(children))) = index.get(path) {
                    let next_depth = *depth + 1;
                    stack.push((*children, 0, next_depth));
                }
            }
            rows
        };
        let root_loading = directories
            .iter()
            .find(|(parent, dir, ..)| parent.parent() == tree_of.0 && dir.path == root)
            .is_some_and(|(_, _, _, _, loading)| loading.is_some());
        let focus_ready = state.focus_path.as_ref().is_some_and(|path| {
            path == &root || rows.iter().any(|row| Path::new(&row.path) == path)
        });
        let focus_path = if focus_ready {
            state.focus_path.take()
        } else {
            None
        };
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(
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
            state.focus_revision = state.focus_revision.wrapping_add(1).max(1);
            let effect = ExplorerFocusEvent {
                revision: state.focus_revision,
                path: focus_path.to_string_lossy().into_owned(),
                reveal: ExplorerReveal::Followed,
            };
            commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &effect));
        }
        commands.entity(entity).remove::<Dirty<ExplorerTree>>();
    }
}
