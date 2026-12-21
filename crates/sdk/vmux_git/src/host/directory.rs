use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::FileDirEntry;

use crate::platform::{GitPlatform, Host};
use crate::state::GitDirectoryState;

use super::runtime::GitRuntime;
use input::DirectoryInputPlugin;
use tasks::DirectoryTasksPlugin;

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

impl From<&GitDirectoryNavigation> for GitDirectoryState {
    fn from(navigation: &GitDirectoryNavigation) -> Self {
        let Some(current) = navigation.current.as_ref() else {
            return Self::default();
        };
        Self {
            path: current.path.to_string_lossy().into_owned(),
            parent_entries: current.visible_parent_entries(navigation.show_hidden),
            entries: current.visible_entries(navigation.show_hidden),
            children: navigation
                .preview
                .as_ref()
                .map(|preview| preview.visible_entries(navigation.show_hidden)),
            selected: u32::try_from(navigation.selected).unwrap_or(u32::MAX),
            show_hidden: navigation.show_hidden,
        }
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
        Host::read_dir_entries(path)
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

        let state = GitDirectoryState::from(&navigation);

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
            navigation.current.as_ref().and_then(
                |current| current.visible_entry(navigation.show_hidden, navigation.selected)
            ),
            Some(&DirectoryListing::test_entry("visible", true))
        );
    }
}
