#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::ffi::CString;
use std::ffi::OsString;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::fs::File;
use std::io;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::os::unix::ffi::OsStrExt;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::os::unix::io::AsRawFd;
use std::path::Path;

use crate::driver::relocation::RelocationFsDriver;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod other;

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
        let Some(parent) = path.parent() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation target has no parent directory",
            ));
        };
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
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(super) struct DirectoryAnchor {
    directory: File,
    name: CString,
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl DirectoryAnchor {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation path has no parent directory",
            )
        })?;
        let file_name = path.file_name().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation path has no final component",
            )
        })?;
        let bytes = file_name.as_bytes();
        if bytes.is_empty() || bytes.contains(&b'/') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation name must be directory-relative",
            ));
        }
        let name = CString::new(bytes).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation name contains interior nul",
            )
        })?;
        let directory = RelocationFsDriver::open_directory(parent)?;
        Ok(Self { directory, name })
    }

    pub(super) fn raw_fd(&self) -> libc::c_int {
        self.directory.as_raw_fd()
    }

    pub(super) fn name_ptr(&self) -> *const libc::c_char {
        self.name.as_ptr()
    }
}
