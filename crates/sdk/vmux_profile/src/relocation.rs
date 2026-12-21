use std::ffi::OsString;

pub use crate::storage::relocation::NativeRelocation;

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
