use std::ffi::OsString;

pub use crate::storage::relocation::NativeRelocation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryObservation {
    pub exists: bool,
    pub is_dir: bool,
    pub is_symlink: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryChild {
    pub name: OsString,
    pub is_dir: bool,
    pub is_symlink: bool,
}
