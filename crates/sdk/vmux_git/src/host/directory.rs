use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::FileDirEntry;

use crate::platform::DirectoryEntries;
use crate::state::DirectoryState;

use super::runtime::Runtime;
use input::DirectoryInputPlugin;
use tasks::DirectoryTasksPlugin;

mod input;
mod tasks;

pub(super) struct DirectoryPlugin;

impl Plugin for DirectoryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Runtime>()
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

impl From<&GitDirectoryNavigation> for DirectoryState {
    fn from(navigation: &GitDirectoryNavigation) -> Self {
        let Some(current) = navigation.current.as_ref() else {
            return Self::default();
        };
        let parent_entries = if navigation.show_hidden {
            current.parent_entries.clone()
        } else {
            current
                .parent_entries
                .iter()
                .filter(|entry| !entry.name.starts_with('.'))
                .cloned()
                .collect()
        };
        Self {
            path: current.path.to_string_lossy().into_owned(),
            parent_entries,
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
        let mut current = path.to_path_buf();
        while !current.is_dir() && current.pop() {}
        let path = if current.is_dir() && !current.as_os_str().is_empty() {
            current
        } else {
            vmux_path::UserHome::current()
                .map(PathBuf::from)
                .filter(|home| home.is_dir())
                .unwrap_or_else(|| PathBuf::from("/"))
        };
        let parent_path = path.parent().map(Path::to_path_buf);
        let parent_entries = parent_path
            .as_deref()
            .map(|parent| DirectoryEntries::from(parent).0)
            .unwrap_or_default();
        let repo_root = super::repository::Repository::discover(&path)
            .ok()
            .map(|repository| repository.0);
        Self {
            entries: DirectoryEntries::from(path.as_path()).0,
            path,
            parent_path,
            parent_entries,
            repo_root,
        }
    }

    fn visible_entries(&self, show_hidden: bool) -> Vec<FileDirEntry> {
        if show_hidden {
            return self.entries.clone();
        }
        self.entries
            .iter()
            .filter(|entry| !entry.name.starts_with('.'))
            .cloned()
            .collect()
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

        let state = DirectoryState::from(&navigation);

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
