use std::ffi::{OsString, c_void};
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use std::time::UNIX_EPOCH;

use crate::core::repository::GitError;
use crate::windows_exec::{
    CREATE_NO_WINDOW, FILE_FLAG_OPEN_REPARSE_POINT, LOCKFILE_EXCLUSIVE_LOCK, WindowsGitPath,
    WindowsGitToolLookup, WindowsWidePath,
};

#[cfg(feature = "ui")]
use super::GhExecutable;
use super::{
    ConfiguredCommand, ExclusiveLockAttempt, ExclusiveRename, FileDescriptorId, FileIdentity,
    GitExecutable, IndexPathSpec, MetadataIdentity, MetadataMarker, PlatformPath,
    PlatformPathBytes, PlatformQuery, RegularReadFlags, WorktreeFileLocked, WorktreeFileUnlocked,
};

impl From<&mut Command> for ConfiguredCommand {
    fn from(command: &mut Command) -> Self {
        command.creation_flags(CREATE_NO_WINDOW);
        Self(())
    }
}

impl From<PlatformQuery> for GitExecutable {
    fn from(_: PlatformQuery) -> Self {
        let lookup = WindowsGitToolLookup::from("git");
        Self(
            Vec::<PathBuf>::from(&lookup)
                .into_iter()
                .find(|candidate| candidate.is_file())
                .map(PathBuf::into_os_string)
                .unwrap_or_else(|| OsString::from("git.exe")),
        )
    }
}

#[cfg(feature = "ui")]
impl From<PlatformQuery> for GhExecutable {
    fn from(_: PlatformQuery) -> Self {
        let lookup = WindowsGitToolLookup::from("gh");
        Self(
            Vec::<PathBuf>::from(&lookup)
                .into_iter()
                .find(|candidate| candidate.is_file())
                .map(PathBuf::into_os_string)
                .unwrap_or_else(|| OsString::from("gh.exe")),
        )
    }
}

impl From<&Metadata> for MetadataIdentity {
    fn from(metadata: &Metadata) -> Self {
        Self((
            u64::from(metadata.file_attributes()),
            metadata.creation_time(),
        ))
    }
}

impl From<&Metadata> for FileIdentity {
    fn from(_metadata: &Metadata) -> Self {
        Self(None)
    }
}

impl From<&Metadata> for MetadataMarker {
    fn from(metadata: &Metadata) -> Self {
        let (attrs, created) = MetadataIdentity::from(metadata).0;
        if metadata.is_file() {
            let (secs, nanos) = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or((0, 0), |duration| {
                    (
                        duration.as_secs() as i64,
                        i64::from(duration.subsec_nanos()),
                    )
                });
            return Self((attrs, created, metadata.len(), secs, nanos));
        }
        Self((attrs, created, 0, 0, 0))
    }
}

impl TryFrom<&File> for WorktreeFileLocked {
    type Error = GitError;

    fn try_from(file: &File) -> Result<Self, Self::Error> {
        let mut overlapped = Overlapped::default();
        let ok = unsafe {
            LockFileEx(
                file.as_raw_handle(),
                LOCKFILE_EXCLUSIVE_LOCK,
                0,
                1,
                0,
                &mut overlapped,
            )
        };
        if ok == 0 {
            return Err(GitError(format!(
                "failed to acquire worktree lock: {}",
                io::Error::last_os_error()
            )));
        }
        Ok(Self(()))
    }
}

impl From<&File> for WorktreeFileUnlocked {
    fn from(file: &File) -> Self {
        let mut overlapped = Overlapped::default();
        let _ = unsafe { UnlockFileEx(file.as_raw_handle(), 0, 1, 0, &mut overlapped) };
        Self(())
    }
}

impl TryFrom<&File> for ExclusiveLockAttempt {
    type Error = io::Error;

    fn try_from(_file: &File) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "file locking unsupported on this platform",
        ))
    }
}

impl From<&File> for FileDescriptorId {
    fn from(_file: &File) -> Self {
        Self(None)
    }
}

impl From<&mut OpenOptions> for RegularReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        Self(())
    }
}

impl From<&Path> for PlatformPathBytes {
    fn from(path: &Path) -> Self {
        Self(Vec::from(WindowsGitPath::from(path)))
    }
}

impl From<&[u8]> for PlatformPath {
    fn from(bytes: &[u8]) -> Self {
        Self(PathBuf::from(String::from_utf8_lossy(bytes).into_owned()))
    }
}

impl From<&Path> for IndexPathSpec {
    fn from(target: &Path) -> Self {
        Self(OsString::from(&WindowsGitPath::from(target)))
    }
}

impl TryFrom<(&Path, &Path)> for ExclusiveRename {
    type Error = io::Error;

    fn try_from((source, destination): (&Path, &Path)) -> io::Result<Self> {
        let src_wide = WindowsWidePath::from(source);
        let dst_wide = WindowsWidePath::from(destination);
        let ok = unsafe { MoveFileExW(src_wide.0.as_ptr(), dst_wide.0.as_ptr(), 0) };
        if ok != 0 {
            return Ok(Self(()));
        }
        Err(io::Error::last_os_error())
    }
}

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: *mut c_void,
}

impl Default for Overlapped {
    fn default() -> Self {
        Self {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            event: ptr::null_mut(),
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LockFileEx(
        file: *mut c_void,
        flags: u32,
        reserved: u32,
        number_of_bytes_to_lock_low: u32,
        number_of_bytes_to_lock_high: u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn UnlockFileEx(
        file: *mut c_void,
        reserved: u32,
        number_of_bytes_to_unlock_low: u32,
        number_of_bytes_to_unlock_high: u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn MoveFileExW(existing_file_name: *const u16, new_file_name: *const u16, flags: u32) -> i32;
}
