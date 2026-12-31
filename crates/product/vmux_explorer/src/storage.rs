use std::fs::{self, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use vmux_contract::event::FileDirEntry;

pub(crate) struct ExplorerStorage<'a>(pub(crate) &'a Path);

pub(crate) type ExplorerCreateFn<'a> = Box<dyn Fn(bool) -> io::Result<()> + 'a>;
pub(crate) type ExplorerRenameFn<'a> = Box<dyn FnOnce(&Path) -> io::Result<()> + 'a>;
pub(crate) type ExplorerRemoveFn<'a> = Box<dyn FnOnce(bool) -> io::Result<()> + 'a>;

impl<'a> From<ExplorerStorage<'a>> for ExplorerCreateFn<'a> {
    fn from(storage: ExplorerStorage<'a>) -> Self {
        Box::new(move |is_dir| {
            if is_dir {
                fs::create_dir(storage.0)
            } else {
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(storage.0)
                    .map(|_| ())
            }
        })
    }
}

impl<'a> From<ExplorerStorage<'a>> for ExplorerRenameFn<'a> {
    fn from(storage: ExplorerStorage<'a>) -> Self {
        Box::new(move |to| fs::rename(storage.0, to))
    }
}

impl<'a> From<ExplorerStorage<'a>> for ExplorerRemoveFn<'a> {
    fn from(storage: ExplorerStorage<'a>) -> Self {
        Box::new(move |is_dir| {
            if is_dir {
                fs::remove_dir_all(storage.0)
            } else {
                fs::remove_file(storage.0)
            }
        })
    }
}

impl TryFrom<ExplorerStorage<'_>> for Metadata {
    type Error = io::Error;

    fn try_from(storage: ExplorerStorage<'_>) -> io::Result<Self> {
        fs::symlink_metadata(storage.0)
    }
}

impl From<ExplorerStorage<'_>> for Vec<FileDirEntry> {
    fn from(storage: ExplorerStorage<'_>) -> Self {
        let Ok(read) = fs::read_dir(storage.0) else {
            return Vec::new();
        };
        let mut entries: Vec<FileDirEntry> = read
            .flatten()
            .map(|entry| {
                let path = entry.path();
                let is_dir = entry
                    .file_type()
                    .map(|kind| {
                        kind.is_dir()
                            || kind.is_symlink()
                                && fs::metadata(&path)
                                    .map(|metadata| metadata.is_dir())
                                    .unwrap_or(false)
                    })
                    .unwrap_or(false);
                FileDirEntry {
                    name: entry.file_name().to_string_lossy().to_string(),
                    path: path.to_string_lossy().to_string(),
                    is_dir,
                }
            })
            .collect();
        entries.sort_by(|left, right| {
            right
                .is_dir
                .cmp(&left.is_dir)
                .then(left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });
        entries
    }
}

impl From<ExplorerStorage<'_>> for PathBuf {
    fn from(storage: ExplorerStorage<'_>) -> Self {
        let knowledge = vmux_profile::Paths::current().config().join("knowledge");
        let base = if storage.0.is_dir() {
            storage.0
        } else {
            storage.0.parent().unwrap_or(storage.0)
        };
        if base.starts_with(&knowledge) {
            return knowledge;
        }
        let mut directory = base;
        loop {
            if directory.join(".git").exists() {
                return directory.to_path_buf();
            }
            match directory.parent() {
                Some(parent) => directory = parent,
                None => break,
            }
        }
        base.to_path_buf()
    }
}
