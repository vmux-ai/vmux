use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::Task;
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

#[derive(bevy_ecs::system::SystemParam)]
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
        let root = tree_state.root.as_path();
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

#[derive(bevy_ecs::system::SystemParam)]
struct ExplorerTreeActions<'w, 's> {
    trees: Query<'w, 's, (Entity, &'static mut ExplorerTree)>,
    directories: DirectoryQuery<'w, 's>,
    browsers: crate::host::delivery::Surface<'w, 's>,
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
        let mut changed = false;
        match existing {
            Some((dir_entity, expanded, has_entries, is_loading)) => {
                if expand && !expanded {
                    self.commands
                        .entity(dir_entity)
                        .insert(ExplorerDirectoryExpanded);
                    changed = true;
                }
                if force || (!is_loading && !has_entries) {
                    tree.generation = tree.generation.wrapping_add(1).max(1);
                    let generation = tree.generation;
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
                tree.generation = tree.generation.wrapping_add(1).max(1);
                let generation = tree.generation;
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
        let index: HashMap<&Path, (bool, bool, Option<&[FileDirEntry]>)> = self
            .directories
            .iter()
            .filter(|(_, parent, ..)| parent.parent() == tree_entity)
            .map(|(_, _, dir, expanded, entries, loading)| {
                (
                    dir.path.as_path(),
                    (expanded, loading.is_some(), entries.map(|e| e.0.as_slice())),
                )
            })
            .collect();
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
            let (expanded, loading) = index
                .get(path)
                .map_or((false, false), |(e, l, _)| (entry.is_dir && *e, *l));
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
        let Ok((_, tree)) = self.trees.get(tree_entity) else {
            return;
        };
        let root = tree.root.clone();
        let current_dir = match current.is_dir() {
            true => current,
            false => current.parent().unwrap_or(current),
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
        if !tree_changed {
            return;
        }
        self.commands.trigger(ExplorerTreeChanged(tree_entity));
        state.focus_path = Some(current.to_path_buf());
        self.commands.entity(entity).insert(ExplorerTreeDirty);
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
        state.focus_revision = state.focus_revision.wrapping_add(1).max(1);
        let effect = vmux_ecs::event::ExplorerFocusEvent {
            revision: state.focus_revision,
            path: current.to_string_lossy().into_owned(),
            reveal,
        };
        self.commands
            .trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &effect));
    }
}
