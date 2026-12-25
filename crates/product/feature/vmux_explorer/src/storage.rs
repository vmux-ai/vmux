use std::fs::{self, DirEntry, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use vmux_ecs::event::FileDirEntry;

pub(crate) struct ExplorerStorage<'a>(pub(crate) &'a Path);

impl ExplorerStorage<'_> {
    pub(crate) fn create_dir(self) -> io::Result<()> {
        fs::create_dir(self.0)
    }

    pub(crate) fn create_new(self) -> io::Result<()> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.0)
            .map(|_| ())
    }

    pub(crate) fn rename_to(self, to: &Path) -> io::Result<()> {
        fs::rename(self.0, to)
    }

    pub(crate) fn remove_file(self) -> io::Result<()> {
        fs::remove_file(self.0)
    }

    pub(crate) fn remove_dir_all(self) -> io::Result<()> {
        fs::remove_dir_all(self.0)
    }

    pub(crate) fn metadata(self) -> io::Result<Metadata> {
        fs::metadata(self.0)
    }

    pub(crate) fn symlink_metadata(self) -> io::Result<Metadata> {
        fs::symlink_metadata(self.0)
    }

    pub(crate) fn read_dir(self) -> io::Result<Vec<io::Result<DirEntry>>> {
        Ok(fs::read_dir(self.0)?.collect())
    }

    pub(crate) fn read_entries(self) -> Vec<FileDirEntry> {
        let Ok(read) = self.read_dir() else {
            return Vec::new();
        };
        let mut entries: Vec<FileDirEntry> = read
            .into_iter()
            .flatten()
            .map(|entry| {
                let path = entry.path();
                let is_dir = entry
                    .file_type()
                    .map(|kind| {
                        kind.is_dir()
                            || kind.is_symlink()
                                && ExplorerStorage(&path)
                                    .metadata()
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

    pub(crate) fn project_root(self) -> PathBuf {
        let knowledge = vmux_ecs::profile::ProfilePaths::current()
            .config()
            .join("knowledge");
        let base = if self.0.is_dir() {
            self.0
        } else {
            self.0.parent().unwrap_or(self.0)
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
