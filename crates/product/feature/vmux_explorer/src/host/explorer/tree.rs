use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::Task;
use vmux_contract::event::*;
use vmux_ecs::Dirty;

use super::{
    ExplorerDirectoryEntries, ExplorerDirectoryLoading, ExplorerFocusState, ExplorerTree,
    ExplorerTreeChanged, TreeDirectory, TreeDirectoryExpanded,
};

mod actions;
mod sync;

pub(super) struct TreePlugin;

impl Plugin for TreePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ExplorerDirsChanged>()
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

type TreeDirtyReady = (With<Dirty<ExplorerTree>>, With<vmux_ecs::page::PageReady>);

#[derive(bevy_ecs::system::SystemParam)]
struct ExplorerTreeActions<'w, 's> {
    trees: Query<'w, 's, (Entity, &'static mut ExplorerTree)>,
    directories: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static TreeDirectory,
            Has<TreeDirectoryExpanded>,
            Option<&'static ExplorerDirectoryEntries>,
            Option<&'static ExplorerDirectoryLoading>,
        ),
    >,
    clock: Option<Res<'w, vmux_ecs::time::Clock>>,
    commands: Commands<'w, 's>,
}

impl ExplorerTreeActions<'_, '_> {
    fn find_directory(&self, tree: Entity, path: &Path) -> Option<(Entity, bool, bool, bool)> {
        self.directories
            .iter()
            .find(|(_, p, d, ..)| p.parent() == tree && d.path == path)
            .map(|(e, _, _, expanded, entries, loading)| {
                (e, expanded, entries.is_some(), loading.is_some())
            })
    }

    fn ensure_and_load(
        &mut self,
        tree_entity: Entity,
        path: &Path,
        expand: bool,
        force: bool,
    ) -> bool {
        let existing = self.find_directory(tree_entity, path);
        let Ok((_, mut tree)) = self.trees.get_mut(tree_entity) else {
            return false;
        };
        let _ = super::ExplorerTreeTouched::from((&mut *tree, self.clock.as_deref()));
        let (dir_entity, should_load, mut changed) = match existing {
            Some((dir_entity, expanded, has_entries, is_loading)) => {
                let mut changed = false;
                if expand && !expanded {
                    self.commands
                        .entity(dir_entity)
                        .insert(TreeDirectoryExpanded);
                    changed = true;
                }
                (dir_entity, force || (!is_loading && !has_entries), changed)
            }
            None => {
                let mut spawned = self.commands.spawn((
                    ChildOf(tree_entity),
                    TreeDirectory {
                        path: path.to_path_buf(),
                    },
                ));
                if expand {
                    spawned.insert(TreeDirectoryExpanded);
                }
                (spawned.id(), true, true)
            }
        };
        if should_load {
            tree.generation = tree.generation.wrapping_add(1).max(1);
            let generation = tree.generation;
            self.commands
                .entity(dir_entity)
                .insert(ExplorerDirectoryLoading { generation });
            self.commands.spawn(PendingExplorerDirLoad {
                tree: tree_entity,
                directory: dir_entity,
                path: path.to_path_buf(),
                generation,
            });
            changed = true;
        }
        changed
    }

    fn reveal(
        &mut self,
        entity: Entity,
        current: &Path,
        state: &mut ExplorerFocusState,
        tree_entity: Entity,
    ) {
        let Ok((_, tree)) = self.trees.get(tree_entity) else {
            return;
        };
        let root = tree.root.clone();
        let current_dir = if current.is_dir() {
            current
        } else {
            current.parent().unwrap_or(current)
        };
        let Ok(relative) = current_dir.strip_prefix(&root) else {
            return;
        };
        let mut dir = root;
        let mut changed = self.ensure_and_load(tree_entity, &dir, true, false);
        for component in relative.components() {
            dir.push(component);
            changed |= self.ensure_and_load(tree_entity, &dir, true, false);
        }
        if changed {
            self.commands.trigger(ExplorerTreeChanged(tree_entity));
            state.focus_path = Some(current.to_path_buf());
            self.commands
                .entity(entity)
                .insert(Dirty::<ExplorerTree>::new());
        }
    }
}
