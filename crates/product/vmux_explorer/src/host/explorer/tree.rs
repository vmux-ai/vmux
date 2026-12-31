use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::Task;
use vmux_contract::event::*;
use vmux_ecs::Dirty;
use vmux_ecs::time::Clock;

use super::{
    ExplorerDirectoryEntries, ExplorerDirectoryLoading, ExplorerFocusState, ExplorerTree,
    ExplorerTreeChanged, ExplorerTreeTouched, TreeDirectory, TreeDirectoryExpanded,
};

mod actions;
mod sync;

pub(super) struct TreePlugin;

impl Plugin for TreePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ExplorerDirsChanged>()
            .add_observer(ensure_dir)
            .add_observer(reveal_path)
            .add_plugins((sync::SyncPlugin, actions::ActionsPlugin));
    }
}

#[derive(EntityEvent)]
pub(super) struct ExplorerTreeSubtreeEvict {
    #[event_target]
    pub(super) tree: Entity,
    pub(super) path: PathBuf,
}

#[derive(EntityEvent)]
pub(super) struct ExplorerTreeDirRefresh {
    #[event_target]
    pub(super) tree: Entity,
    pub(super) path: PathBuf,
}

#[derive(EntityEvent)]
pub(super) struct EnsureTreeDir {
    #[event_target]
    pub(super) tree: Entity,
    pub(super) path: PathBuf,
    pub(super) expand: bool,
    pub(super) force: bool,
    pub(super) notify: bool,
}

#[derive(EntityEvent)]
pub(super) struct RevealTreePath {
    #[event_target]
    pub(super) entity: Entity,
    pub(super) tree: Entity,
    pub(super) path: PathBuf,
}

#[derive(Component)]
struct PendingExplorerDirLoad {
    tree: Entity,
    directory: Entity,
    path: PathBuf,
    generation: u64,
}

#[derive(Component)]
struct ExplorerDirLoadTask {
    tree: Entity,
    directory: Entity,
    path: PathBuf,
    generation: u64,
    task: Task<Vec<FileDirEntry>>,
}

fn ensure_dir(
    trigger: On<EnsureTreeDir>,
    mut trees: Query<&mut ExplorerTree>,
    directories: Query<(
        Entity,
        &ChildOf,
        &TreeDirectory,
        Has<TreeDirectoryExpanded>,
        Option<&ExplorerDirectoryEntries>,
        Option<&ExplorerDirectoryLoading>,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(mut tree) = trees.get_mut(event.tree) else {
        return;
    };
    let _ = ExplorerTreeTouched::from((&mut *tree, clock.as_deref()));
    let existing = directories
        .iter()
        .find(|(_, parent, dir, ..)| parent.parent() == event.tree && dir.path == event.path)
        .map(|(e, _, _, expanded, entries, loading)| {
            (e, expanded, entries.is_some(), loading.is_some())
        });
    let (dir_entity, should_load, mut changed) = match existing {
        Some((dir_entity, expanded, has_entries, is_loading)) => {
            let mut changed = false;
            if event.expand && !expanded {
                commands.entity(dir_entity).insert(TreeDirectoryExpanded);
                changed = true;
            }
            (
                dir_entity,
                event.force || (!is_loading && !has_entries),
                changed,
            )
        }
        None => {
            let mut spawned = commands.spawn((
                ChildOf(event.tree),
                TreeDirectory {
                    path: event.path.clone(),
                },
            ));
            if event.expand {
                spawned.insert(TreeDirectoryExpanded);
            }
            (spawned.id(), true, true)
        }
    };
    if should_load {
        tree.generation = tree.generation.wrapping_add(1).max(1);
        let generation = tree.generation;
        commands
            .entity(dir_entity)
            .insert(ExplorerDirectoryLoading { generation });
        commands.spawn(PendingExplorerDirLoad {
            tree: event.tree,
            directory: dir_entity,
            path: event.path.clone(),
            generation,
        });
        changed = true;
    }
    if event.notify && changed {
        commands.trigger(ExplorerTreeChanged(event.tree));
    }
}

fn reveal_path(
    trigger: On<RevealTreePath>,
    mut focus_states: Query<&mut ExplorerFocusState>,
    mut trees: Query<&mut ExplorerTree>,
    directories: Query<(
        Entity,
        &ChildOf,
        &TreeDirectory,
        Has<TreeDirectoryExpanded>,
        Option<&ExplorerDirectoryEntries>,
        Option<&ExplorerDirectoryLoading>,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(mut tree) = trees.get_mut(event.tree) else {
        return;
    };
    let root = tree.root.clone();
    let current = event.path.as_path();
    let current_dir = if current.is_dir() {
        current
    } else {
        current.parent().unwrap_or(current)
    };
    let Ok(relative) = current_dir.strip_prefix(&root) else {
        return;
    };
    let mut dir = root;
    let mut paths = vec![dir.clone()];
    for component in relative.components() {
        dir.push(component);
        paths.push(dir.clone());
    }
    let _ = ExplorerTreeTouched::from((&mut *tree, clock.as_deref()));
    let mut changed = false;
    for path in paths {
        let existing = directories
            .iter()
            .find(|(_, parent, entry, ..)| parent.parent() == event.tree && entry.path == path)
            .map(|(e, _, _, expanded, entries, loading)| {
                (e, expanded, entries.is_some(), loading.is_some())
            });
        let (dir_entity, should_load) = match existing {
            Some((dir_entity, expanded, has_entries, is_loading)) => {
                if !expanded {
                    commands.entity(dir_entity).insert(TreeDirectoryExpanded);
                    changed = true;
                }
                (dir_entity, !is_loading && !has_entries)
            }
            None => {
                let dir_entity = commands
                    .spawn((
                        ChildOf(event.tree),
                        TreeDirectory { path: path.clone() },
                        TreeDirectoryExpanded,
                    ))
                    .id();
                changed = true;
                (dir_entity, true)
            }
        };
        if should_load {
            tree.generation = tree.generation.wrapping_add(1).max(1);
            let generation = tree.generation;
            commands
                .entity(dir_entity)
                .insert(ExplorerDirectoryLoading { generation });
            commands.spawn(PendingExplorerDirLoad {
                tree: event.tree,
                directory: dir_entity,
                path,
                generation,
            });
            changed = true;
        }
    }
    if changed {
        commands.trigger(ExplorerTreeChanged(event.tree));
        if let Ok(mut state) = focus_states.get_mut(event.entity) {
            state.focus_path = Some(event.path.clone());
        }
        commands
            .entity(event.entity)
            .insert(Dirty::<ExplorerTree>::default());
    }
}
