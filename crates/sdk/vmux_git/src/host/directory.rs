use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::FileDirEntry;

use crate::state::GitDirectoryState;

use super::runtime::GitRuntime;
use input::DirectoryInputPlugin;
use tasks::{DirectoryTasksPlugin, PendingDirectoryPreview};

mod input;
mod tasks;

pub(super) struct DirectoryPlugin;

impl Plugin for DirectoryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GitRuntime>()
            .add_plugins((DirectoryInputPlugin, DirectoryTasksPlugin));
    }
}

#[derive(Component)]
pub(super) struct GitDirectoryNavigation {
    current: Option<DirectoryListing>,
    preview: Option<DirectoryListing>,
    selected: usize,
    show_hidden: bool,
    load_revision: u64,
    preview_revision: u64,
}

impl Default for GitDirectoryNavigation {
    fn default() -> Self {
        Self {
            current: None,
            preview: None,
            selected: 0,
            show_hidden: true,
            load_revision: 0,
            preview_revision: 0,
        }
    }
}

pub(super) struct GitDirectoryNavigationOps<'a>(pub(super) &'a GitDirectoryNavigation);

impl<'a> GitDirectoryNavigationOps<'a> {
    pub(super) fn state(self) -> GitDirectoryState {
        let Some(current) = self.0.current.as_ref() else {
            return GitDirectoryState::default();
        };
        GitDirectoryState {
            path: current.path.to_string_lossy().into_owned(),
            parent_entries: current.visible_parent_entries(self.0.show_hidden),
            entries: current.visible_entries(self.0.show_hidden),
            children: self
                .0
                .preview
                .as_ref()
                .map(|preview| preview.visible_entries(self.0.show_hidden)),
            selected: u32::try_from(self.0.selected).unwrap_or(u32::MAX),
            show_hidden: self.0.show_hidden,
        }
    }

    fn selected_entry(self) -> Option<&'a FileDirEntry> {
        self.0
            .current
            .as_ref()?
            .visible_entry(self.0.show_hidden, self.0.selected)
    }
}

pub(super) struct GitDirectoryNavigationMut<'a>(pub(super) &'a mut GitDirectoryNavigation);

impl GitDirectoryNavigationMut<'_> {
    fn select(&mut self, index: usize) -> Option<PendingDirectoryPreview> {
        let entries = self
            .0
            .current
            .as_ref()
            .map(|current| current.visible_entries(self.0.show_hidden))
            .unwrap_or_default();
        self.0.selected = index.min(entries.len().saturating_sub(1));
        self.0.preview = None;
        self.0.preview_revision = self.0.preview_revision.wrapping_add(1).max(1);
        entries
            .get(self.0.selected)
            .filter(|entry| entry.is_dir)
            .map(|entry| PendingDirectoryPreview {
                revision: self.0.preview_revision,
                path: PathBuf::from(&entry.path),
            })
    }

    fn next_load_revision(&mut self) -> u64 {
        self.0.load_revision = self.0.load_revision.wrapping_add(1).max(1);
        self.0.load_revision
    }
}

#[derive(Clone)]
struct DirectoryListing {
    path: PathBuf,
    parent_path: Option<PathBuf>,
    entries: Vec<FileDirEntry>,
    parent_entries: Vec<FileDirEntry>,
    repo_root: Option<PathBuf>,
}

impl DirectoryListing {
    fn read(path: &Path) -> Self {
        let path = Self::initial_path(path);
        let parent_path = path.parent().map(Path::to_path_buf);
        let parent_entries = parent_path
            .as_deref()
            .map(Self::read_entries)
            .unwrap_or_default();
        let repo_root = super::repository::GitRepository::discover(&path)
            .ok()
            .map(|repository| {
                crate::core::repository::GitRepositoryOps(&repository)
                    .path()
                    .to_path_buf()
            });
        Self {
            entries: Self::read_entries(&path),
            path,
            parent_path,
            parent_entries,
            repo_root,
        }
    }

    fn initial_path(path: &Path) -> PathBuf {
        let mut current = path.to_path_buf();
        while !current.is_dir() && current.pop() {}
        if current.is_dir() && !current.as_os_str().is_empty() {
            return current;
        }
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_dir())
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    fn read_entries(path: &Path) -> Vec<FileDirEntry> {
        crate::driver::GitFsIo::read_entries(path)
    }

    fn visible_entries(&self, show_hidden: bool) -> Vec<FileDirEntry> {
        Self::visible(&self.entries, show_hidden)
    }

    fn visible_parent_entries(&self, show_hidden: bool) -> Vec<FileDirEntry> {
        Self::visible(&self.parent_entries, show_hidden)
    }

    fn visible_entry(&self, show_hidden: bool, index: usize) -> Option<&FileDirEntry> {
        if show_hidden {
            return self.entries.get(index);
        }
        self.entries
            .iter()
            .filter(|entry| !entry.name.starts_with('.'))
            .nth(index)
    }

    fn visible(entries: &[FileDirEntry], show_hidden: bool) -> Vec<FileDirEntry> {
        if show_hidden {
            return entries.to_vec();
        }
        entries
            .iter()
            .filter(|entry| !entry.name.starts_with('.'))
            .cloned()
            .collect()
    }

    #[cfg(test)]
    fn test_entry(name: &str, is_dir: bool) -> FileDirEntry {
        FileDirEntry {
            name: name.to_string(),
            path: format!("/tmp/{name}"),
            is_dir,
        }
    }
}

#[derive(EntityEvent)]
struct DirectoryLoad {
    #[event_target]
    webview: Entity,
    path: String,
    came_from: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_filters_hidden_entries_before_indexing() {
        let navigation = GitDirectoryNavigation {
            current: Some(DirectoryListing {
                path: "/tmp".into(),
                parent_path: Some("/".into()),
                entries: vec![
                    DirectoryListing::test_entry(".hidden", true),
                    DirectoryListing::test_entry("visible", true),
                ],
                parent_entries: vec![
                    DirectoryListing::test_entry(".parent", true),
                    DirectoryListing::test_entry("sibling", true),
                ],
                repo_root: None,
            }),
            preview: Some(DirectoryListing {
                path: "/tmp/visible".into(),
                parent_path: Some("/tmp".into()),
                entries: vec![
                    DirectoryListing::test_entry(".child", false),
                    DirectoryListing::test_entry("file", false),
                ],
                parent_entries: Vec::new(),
                repo_root: None,
            }),
            selected: 0,
            show_hidden: false,
            load_revision: 0,
            preview_revision: 0,
        };

        let state = GitDirectoryNavigationOps(&navigation).state();

        assert_eq!(
            state.entries,
            vec![DirectoryListing::test_entry("visible", true)]
        );
        assert_eq!(
            state.parent_entries,
            vec![DirectoryListing::test_entry("sibling", true)]
        );
        assert_eq!(
            state.children,
            Some(vec![DirectoryListing::test_entry("file", false)])
        );
        assert_eq!(
            GitDirectoryNavigationOps(&navigation).selected_entry(),
            Some(&DirectoryListing::test_entry("visible", true))
        );
    }
}
