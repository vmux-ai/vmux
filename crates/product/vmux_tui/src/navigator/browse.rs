use std::path::{Path, PathBuf};

use crate::platform::{Host, WorkspacePlatform};
use crate::render::SanitizedTerminalText;

use super::{DirRow, FileNavigator};

#[derive(Clone, Copy)]
pub(super) struct NavigatorListing<'a> {
    pub(super) filter: &'a str,
    pub(super) entries: &'a [DirRow],
    pub(super) selected: usize,
}

impl<'a> From<&'a FileNavigator> for NavigatorListing<'a> {
    fn from(nav: &'a FileNavigator) -> Self {
        Self {
            filter: &nav.filter,
            entries: &nav.entries,
            selected: nav.selected,
        }
    }
}

impl<'a> NavigatorListing<'a> {
    pub(super) fn visible_indices(self) -> Vec<usize> {
        if self.filter.is_empty() {
            return (0..self.entries.len()).collect();
        }
        let needle = self.filter.to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.0.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }

    pub(super) fn selected_entry(self) -> Option<&'a DirRow> {
        let visible = self.visible_indices();
        let idx = *visible.get(self.selected)?;
        self.entries.get(idx)
    }

    pub(super) fn target_dir(self, current_dir: &Path) -> PathBuf {
        if let Some((_, path, is_dir)) = self.selected_entry()
            && *is_dir
        {
            return path.clone();
        }
        current_dir.to_path_buf()
    }
}

pub(super) struct NavigatorPreview {
    pub(super) lines: Vec<String>,
    pub(super) is_dir: bool,
}

impl NavigatorPreview {
    pub(super) fn load(entry: Option<&DirRow>, show_hidden: bool) -> Self {
        let Some((_, path, is_dir)) = entry else {
            return Self {
                lines: vec!["(empty directory)".to_owned()],
                is_dir: false,
            };
        };
        if *is_dir {
            let children = Host::list_dir(path, show_hidden);
            let lines = if children.is_empty() {
                vec!["(empty directory)".to_owned()]
            } else {
                children
                    .into_iter()
                    .take(64)
                    .map(|(name, _, child_dir)| {
                        let clean = SanitizedTerminalText(&name).clean();
                        if child_dir {
                            format!("{clean}/")
                        } else {
                            clean
                        }
                    })
                    .collect()
            };
            Self {
                lines,
                is_dir: true,
            }
        } else {
            Self {
                lines: Host::read_preview(path, 48),
                is_dir: false,
            }
        }
    }
}

pub(super) struct NavigatorSnapshot {
    pub(super) entries: Vec<DirRow>,
    pub(super) parent_entries: Vec<DirRow>,
    pub(super) selected: usize,
    pub(super) preview: NavigatorPreview,
}

impl NavigatorSnapshot {
    pub(super) fn load(
        dir: &Path,
        show_hidden: bool,
        filter: &str,
        select_name: Option<&str>,
    ) -> Self {
        let entries = Host::list_dir(dir, show_hidden);
        let parent_entries = dir
            .parent()
            .map(|p| Host::list_dir(p, show_hidden))
            .unwrap_or_default();
        let visible = NavigatorListing {
            filter,
            entries: &entries,
            selected: 0,
        }
        .visible_indices();
        let selected = select_name
            .and_then(|name| {
                visible
                    .iter()
                    .position(|&idx| entries.get(idx).is_some_and(|e| e.0 == name))
            })
            .unwrap_or(0);
        let entry = NavigatorListing {
            filter,
            entries: &entries,
            selected,
        }
        .selected_entry();
        let preview = NavigatorPreview::load(entry, show_hidden);
        Self {
            entries,
            parent_entries,
            selected,
            preview,
        }
    }
}
