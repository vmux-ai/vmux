use std::io;
use std::path::{Path, PathBuf};

use vmux_path::{DirectoryEntries, EntryMetadata};

use crate::render::SanitizedTerminalText;
use crate::storage::PreviewFile;

use super::{DirRow, FileNavigator};

#[derive(Clone, Copy)]
pub(super) struct NavigatorListing<'a> {
    pub(super) filter: &'a str,
    pub(super) entries: &'a [DirRow],
    pub(super) selected: usize,
    pub(super) current_dir: &'a Path,
}

impl<'a> From<&'a FileNavigator> for NavigatorListing<'a> {
    fn from(nav: &'a FileNavigator) -> Self {
        Self {
            filter: &nav.filter,
            entries: &nav.entries,
            selected: nav.selected,
            current_dir: &nav.current_dir,
        }
    }
}

impl From<NavigatorListing<'_>> for Vec<usize> {
    fn from(listing: NavigatorListing<'_>) -> Self {
        if listing.filter.is_empty() {
            return (0..listing.entries.len()).collect();
        }
        let needle = listing.filter.to_lowercase();
        listing
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.0.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }
}

impl<'a> From<NavigatorListing<'a>> for Option<&'a DirRow> {
    fn from(listing: NavigatorListing<'a>) -> Self {
        let visible = Vec::<usize>::from(listing);
        let idx = *visible.get(listing.selected)?;
        listing.entries.get(idx)
    }
}

impl From<NavigatorListing<'_>> for PathBuf {
    fn from(listing: NavigatorListing<'_>) -> Self {
        if let Some((_, path, is_dir)) = Option::<&DirRow>::from(listing)
            && *is_dir
        {
            return path.clone();
        }
        listing.current_dir.to_path_buf()
    }
}

pub(super) struct DirCheck(pub(super) bool);

impl From<&Path> for DirCheck {
    fn from(path: &Path) -> Self {
        Self(EntryMetadata::try_from(path).is_ok_and(|meta| meta.0.is_dir()))
    }
}

struct DirListing(Vec<DirRow>);

impl From<(&Path, bool)> for DirListing {
    fn from((path, show_hidden): (&Path, bool)) -> Self {
        let Ok(DirectoryEntries(read_dir)) = DirectoryEntries::try_from(path) else {
            return Self(Vec::new());
        };
        let mut entries = Vec::new();
        for entry in read_dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            let entry_path = entry.path();
            let is_dir =
                EntryMetadata::try_from(entry_path.as_path()).is_ok_and(|meta| meta.0.is_dir());
            entries.push((name, entry_path, is_dir));
            if entries.len() >= 512 {
                break;
            }
        }
        entries.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        });
        Self(entries)
    }
}

struct PreviewLines(Vec<String>);

impl From<(&Path, usize)> for PreviewLines {
    fn from((path, max_lines): (&Path, usize)) -> Self {
        let mut file = match PreviewFile::try_from(path) {
            Ok(PreviewFile(Some(file))) => file,
            Ok(PreviewFile(None)) => return Self(vec!["(special file)".to_owned()]),
            Err(_) => return Self(vec!["(unreadable)".to_owned()]),
        };
        let Ok(meta) = file.metadata() else {
            return Self(vec!["(unreadable)".to_owned()]);
        };
        if !meta.file_type().is_file() {
            return Self(vec!["(special file)".to_owned()]);
        }
        let mut buf = vec![0u8; 8192];
        let count = io::Read::read(&mut file, &mut buf).unwrap_or(0);
        buf.truncate(count);
        if buf.is_empty() {
            return Self(vec!["(empty file)".to_owned()]);
        }
        if buf.contains(&0) {
            return Self(vec![format!("(binary file · {} bytes)", meta.len())]);
        }
        Self(
            String::from_utf8_lossy(&buf)
                .lines()
                .take(max_lines)
                .map(|line| String::from(SanitizedTerminalText(line)))
                .collect(),
        )
    }
}

pub(super) struct NavigatorPreview {
    pub(super) lines: Vec<String>,
    pub(super) is_dir: bool,
}

impl From<(Option<&DirRow>, bool)> for NavigatorPreview {
    fn from((entry, show_hidden): (Option<&DirRow>, bool)) -> Self {
        let Some((_, path, is_dir)) = entry else {
            return Self {
                lines: vec!["(empty directory)".to_owned()],
                is_dir: false,
            };
        };
        if *is_dir {
            let children = DirListing::from((path.as_path(), show_hidden)).0;
            let lines = if children.is_empty() {
                vec!["(empty directory)".to_owned()]
            } else {
                children
                    .into_iter()
                    .take(64)
                    .map(|(name, _, child_dir)| {
                        let clean = String::from(SanitizedTerminalText(&name));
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
                lines: PreviewLines::from((path.as_path(), 48)).0,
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

impl From<(&Path, bool, &str, Option<&str>)> for NavigatorSnapshot {
    fn from((dir, show_hidden, filter, select_name): (&Path, bool, &str, Option<&str>)) -> Self {
        let entries = DirListing::from((dir, show_hidden)).0;
        let parent_entries = dir
            .parent()
            .map(|p| DirListing::from((p, show_hidden)).0)
            .unwrap_or_default();
        let visible = Vec::<usize>::from(NavigatorListing {
            filter,
            entries: &entries,
            selected: 0,
            current_dir: dir,
        });
        let selected = select_name
            .and_then(|name| {
                visible
                    .iter()
                    .position(|&idx| entries.get(idx).is_some_and(|e| e.0 == name))
            })
            .unwrap_or(0);
        let entry = Option::<&DirRow>::from(NavigatorListing {
            filter,
            entries: &entries,
            selected,
            current_dir: dir,
        });
        let preview = NavigatorPreview::from((entry, show_hidden));
        Self {
            entries,
            parent_entries,
            selected,
            preview,
        }
    }
}
