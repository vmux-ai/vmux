use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use bevy::tasks::Task;
use vmux_ecs::event::*;

use super::{
    ExplorerDirectory, ExplorerDirectoryEntries, ExplorerDirectoryExpanded,
    ExplorerDirectoryLoading, ExplorerDirsChanged, ExplorerState, ExplorerTree,
    ExplorerTreeChanged, ExplorerTreeDirty,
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
struct ExplorerDirLoadRequest {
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

type TreeDirtyReady = (With<ExplorerTreeDirty>, With<vmux_ecs::page::PageReady>);

type DirectoryQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static ExplorerDirectory,
        Has<ExplorerDirectoryExpanded>,
        Option<&'static ExplorerDirectoryEntries>,
        Option<&'static ExplorerDirectoryLoading>,
    ),
>;

#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct ExplorerTreeLookup<'w, 's> {
    trees: Query<'w, 's, &'static ExplorerTree>,
    directories: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static ExplorerDirectory,
            Option<&'static ExplorerDirectoryEntries>,
        ),
    >,
}

impl ExplorerTreeLookup<'_, '_> {
    pub(super) fn create_parent(&self, tree: Entity, selected: &Path) -> Option<PathBuf> {
        let tree_state = self.trees.get(tree).ok()?;
        let root = super::ExplorerTreeOps(tree_state).root();
        if selected.as_os_str().is_empty() {
            return Some(root.to_path_buf());
        }
        if selected == root {
            return Some(selected.to_path_buf());
        }
        for (parent, dir, entries) in &self.directories {
            if parent.parent() != tree {
                continue;
            }
            if dir.path == selected {
                return Some(selected.to_path_buf());
            }
            if let Some(entries) = entries
                && entries
                    .0
                    .iter()
                    .any(|entry| entry.is_dir && Path::new(&entry.path) == selected)
            {
                return Some(selected.to_path_buf());
            }
        }
        let parent = selected
            .parent()
            .filter(|parent| vmux_path::ScopedPath::resolve(root, parent).is_ok())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.to_path_buf());
        Some(parent)
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct ExplorerTreeActions<'w, 's> {
    trees: Query<'w, 's, (Entity, &'static mut ExplorerTree)>,
    directories: DirectoryQuery<'w, 's>,
    browsers: crate::host::delivery::Surface<'w, 's>,
    commands: Commands<'w, 's>,
}

impl ExplorerTreeActions<'_, '_> {
    fn find_directory(
        &self,
        tree_entity: Entity,
        path: &Path,
    ) -> Option<(Entity, bool, bool, bool)> {
        for (entity, parent, dir, expanded, entries, loading) in &self.directories {
            if parent.parent() == tree_entity && dir.path == path {
                return Some((entity, expanded, entries.is_some(), loading.is_some()));
            }
        }
        None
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
        super::ExplorerTreeMut(&mut tree).use_now();
        let mut changed = false;
        match existing {
            Some((dir_entity, expanded, has_entries, is_loading)) => {
                if expand && !expanded {
                    self.commands
                        .entity(dir_entity)
                        .insert(ExplorerDirectoryExpanded);
                    changed = true;
                }
                let should_load = force || (!is_loading && !has_entries);
                if should_load && (!is_loading || force) {
                    let generation = super::ExplorerTreeMut(&mut tree).next_generation();
                    self.commands
                        .entity(dir_entity)
                        .insert(ExplorerDirectoryLoading { generation });
                    self.commands.spawn(ExplorerDirLoadRequest {
                        tree: tree_entity,
                        directory: dir_entity,
                        path: path.to_path_buf(),
                        generation,
                    });
                    changed = true;
                }
            }
            None => {
                let generation = super::ExplorerTreeMut(&mut tree).next_generation();
                let mut spawned = self.commands.spawn((
                    ChildOf(tree_entity),
                    ExplorerDirectory {
                        path: path.to_path_buf(),
                    },
                    ExplorerDirectoryLoading { generation },
                ));
                if expand {
                    spawned.insert(ExplorerDirectoryExpanded);
                }
                let dir_entity = spawned.id();
                self.commands.spawn(ExplorerDirLoadRequest {
                    tree: tree_entity,
                    directory: dir_entity,
                    path: path.to_path_buf(),
                    generation,
                });
                changed = true;
            }
        }
        changed
    }

    fn rows(&self, tree_entity: Entity, root: &Path) -> Vec<TreeRow> {
        let mut index: HashMap<&Path, (bool, bool, Option<&[FileDirEntry]>)> = HashMap::new();
        for (_, parent, dir, expanded, entries, loading) in &self.directories {
            if parent.parent() != tree_entity {
                continue;
            }
            index.insert(
                dir.path.as_path(),
                (
                    expanded,
                    loading.is_some(),
                    entries.map(|entries| entries.0.as_slice()),
                ),
            );
        }
        let mut rows = Vec::new();
        Self::append_rows(&index, root, 0, &mut rows);
        rows
    }

    fn append_rows(
        index: &HashMap<&Path, (bool, bool, Option<&[FileDirEntry]>)>,
        directory: &Path,
        depth: u16,
        rows: &mut Vec<TreeRow>,
    ) {
        let Some((_, _, Some(entries))) = index.get(directory) else {
            return;
        };
        for entry in *entries {
            let path = Path::new(&entry.path);
            let (expanded, loading) = match index.get(path) {
                Some((expanded, loading, _)) => (entry.is_dir && *expanded, *loading),
                None => (false, false),
            };
            rows.push(TreeRow {
                name: entry.name.clone(),
                path: entry.path.clone(),
                depth,
                is_dir: entry.is_dir,
                expanded,
                loading,
            });
            if expanded {
                Self::append_rows(index, path, depth + 1, rows);
            }
        }
    }

    fn reveal(
        &mut self,
        entity: Entity,
        current: &Path,
        state: &mut ExplorerState,
        tree_entity: Entity,
    ) {
        let root = match self.trees.get(tree_entity) {
            Ok((_, tree)) => super::ExplorerTreeOps(tree).root().to_path_buf(),
            Err(_) => return,
        };
        let current_dir = if current.is_dir() {
            current
        } else {
            current.parent().unwrap_or(current)
        };
        let Ok(relative) = current_dir.strip_prefix(&root) else {
            return;
        };
        let mut dir = root;
        let mut tree_changed = self.ensure_and_load(tree_entity, &dir, true, false);
        for component in relative.components() {
            dir.push(component);
            tree_changed |= self.ensure_and_load(tree_entity, &dir, true, false);
        }
        if tree_changed {
            self.commands.trigger(ExplorerTreeChanged(tree_entity));
            state.focus_path = Some(current.to_path_buf());
            self.commands.entity(entity).insert(ExplorerTreeDirty);
        }
    }

    fn focus(
        &mut self,
        entity: Entity,
        current: &Path,
        reveal: ExplorerReveal,
        state: &mut ExplorerState,
    ) {
        if !self.browsers.can_emit_to(&entity) {
            return;
        }
        let effect = super::ExplorerStateMut(state).focus_effect(current, reveal);
        self.commands
            .trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &effect));
    }
}
