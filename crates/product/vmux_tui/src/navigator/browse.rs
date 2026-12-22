use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use vmux_job::Job;

use crate::platform::{Host, TuiPlatform};
use crate::render::SanitizedTerminalText;

use super::{DirRow, FileNavigator};

#[derive(Clone)]
pub(super) struct CheckDir(pub(super) PathBuf);

impl Job for CheckDir {
    type Output = bool;

    fn run(self) -> Self::Output {
        fs::metadata(self.0).is_ok_and(|meta| meta.is_dir())
    }
}

#[derive(Clone)]
struct ListDir {
    path: PathBuf,
    show_hidden: bool,
}

impl Job for ListDir {
    type Output = Vec<DirRow>;

    fn run(self) -> Self::Output {
        let Ok(read_dir) = fs::read_dir(&self.path) else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        for entry in read_dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !self.show_hidden && name.starts_with('.') {
                continue;
            }
            let entry_path = entry.path();
            let is_dir = fs::metadata(&entry_path).is_ok_and(|meta| meta.is_dir());
            entries.push((name, entry_path, is_dir));
            if entries.len() >= 512 {
                break;
            }
        }
        entries.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        });
        entries
    }
}

#[derive(Clone)]
struct ReadPreview {
    path: PathBuf,
    max_lines: usize,
}

impl Job for ReadPreview {
    type Output = Vec<String>;

    fn run(self) -> Self::Output {
        let mut options = fs::OpenOptions::new();
        options.read(true);
        if !Host::prepare_preview_open(&self.path, &mut options) {
            return vec!["(special file)".to_owned()];
        }
        let Ok(mut file) = options.open(&self.path) else {
            return vec!["(unreadable)".to_owned()];
        };
        let Ok(meta) = file.metadata() else {
            return vec!["(unreadable)".to_owned()];
        };
        if !meta.file_type().is_file() {
            return vec!["(special file)".to_owned()];
        }
        let mut buf = vec![0u8; 8192];
        let count = io::Read::read(&mut file, &mut buf).unwrap_or(0);
        buf.truncate(count);
        if buf.is_empty() {
            return vec!["(empty file)".to_owned()];
        }
        if buf.contains(&0) {
            return vec![format!("(binary file · {} bytes)", meta.len())];
        }
        String::from_utf8_lossy(&buf)
            .lines()
            .take(self.max_lines)
            .map(|line| SanitizedTerminalText(line).clean())
            .collect()
    }
}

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
            let children = ListDir {
                path: path.clone(),
                show_hidden,
            }
            .run();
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
                lines: ReadPreview {
                    path: path.clone(),
                    max_lines: 48,
                }
                .run(),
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
        let entries = ListDir {
            path: dir.to_path_buf(),
            show_hidden,
        }
        .run();
        let parent_entries = dir
            .parent()
            .map(|p| {
                ListDir {
                    path: p.to_path_buf(),
                    show_hidden,
                }
                .run()
            })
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
