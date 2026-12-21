use std::ffi::OsString;
use std::io;
use std::path::Path;

use crate::driver::relocation::RelocationFsDriver;
use crate::platform::{Platform, ProfilePlatform};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryObservation {
    pub exists: bool,
    pub is_dir: bool,
    pub is_symlink: bool,
}

impl EntryObservation {
    pub fn is_missing(self) -> bool {
        !self.exists
    }

    pub fn is_directory(self) -> bool {
        self.exists && self.is_dir && !self.is_symlink
    }

    pub fn is_symlink(self) -> bool {
        self.exists && self.is_symlink
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryChild {
    pub name: OsString,
    pub is_dir: bool,
    pub is_symlink: bool,
}

impl DirectoryChild {
    pub fn is_directory(&self) -> bool {
        self.is_dir && !self.is_symlink
    }
}

pub struct NativeRelocation;

impl NativeRelocation {
    pub fn observe(path: &Path) -> io::Result<EntryObservation> {
        RelocationFsDriver::observe(path)
    }

    pub fn read_directory_entries(path: &Path) -> io::Result<Vec<DirectoryChild>> {
        RelocationFsDriver::read_directory_entries(path)
    }

    pub fn ensure_parent(path: &Path) -> io::Result<()> {
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation target has no parent directory",
            )
        })?;
        RelocationFsDriver::create_dir_all(parent)
    }

    pub fn remove_empty_directory(path: &Path) -> io::Result<()> {
        let observation = Self::observe(path)?;
        if observation.is_missing() {
            return Ok(());
        }
        if observation.is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to prune symlink",
            ));
        }
        if !observation.is_directory() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to prune non-directory",
            ));
        }
        RelocationFsDriver::remove_dir(path)
    }

    pub fn read_display_name(path: &Path) -> io::Result<Option<String>> {
        RelocationFsDriver::read_display_name(path)
    }

    pub fn relocate_no_replace(source: &Path, target: &Path) -> io::Result<()> {
        Platform::relocate_no_replace(source, target)
    }
}
