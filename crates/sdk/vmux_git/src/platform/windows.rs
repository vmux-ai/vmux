use std::ffi::{OsString, c_void};
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use crate::core::repository::GitError;
use crate::windows_exec::{
    CREATE_NO_WINDOW, FILE_FLAG_OPEN_REPARSE_POINT, LOCKFILE_EXCLUSIVE_LOCK, WindowsGitPath,
    WindowsGitToolLookup, WindowsWidePath,
};

use super::GitPlatform;

pub(crate) struct Host;

impl GitPlatform for Host {
    fn configure_command(command: &mut Command) {
        command.creation_flags(CREATE_NO_WINDOW);
    }

    fn git_executable() -> OsString {
        WindowsGitToolLookup::from_env("git")
            .resolve_with(|candidate| candidate.is_file().then(|| candidate.to_path_buf()))
            .map(PathBuf::into_os_string)
            .unwrap_or_else(|| OsString::from("git.exe"))
    }

    #[cfg(feature = "ui")]
    fn gh_executable() -> OsString {
        WindowsGitToolLookup::from_env("gh")
            .resolve_with(|candidate| candidate.is_file().then(|| candidate.to_path_buf()))
            .map(PathBuf::into_os_string)
            .unwrap_or_else(|| OsString::from("gh.exe"))
    }

    fn metadata_identity(metadata: &Metadata) -> (u64, u64) {
        (
            u64::from(metadata.file_attributes()),
            metadata.creation_time(),
        )
    }

    fn file_identity(_metadata: &Metadata) -> Option<(u64, u64)> {
        None
    }

    fn metadata_marker(metadata: &Metadata) -> (u64, u64, u64, i64, i64) {
        let (attrs, created) = Self::metadata_identity(metadata);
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
            return (attrs, created, metadata.len(), secs, nanos);
        }
        (attrs, created, 0, 0, 0)
    }

    fn lock_worktree_file(file: &File) -> Result<(), GitError> {
        let mut overlapped = Overlapped::zeroed();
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
                std::io::Error::last_os_error()
            )));
        }
        Ok(())
    }

    fn unlock_worktree_file(file: &File) {
        let mut overlapped = Overlapped::zeroed();
        let _ = unsafe { UnlockFileEx(file.as_raw_handle(), 0, 1, 0, &mut overlapped) };
    }

    fn try_lock_exclusive(_file: &File) -> io::Result<bool> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "file locking unsupported on this platform",
        ))
    }

    fn file_descriptor_id(_file: &File) -> Option<String> {
        None
    }

    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }

    fn path_bytes(path: &Path) -> Vec<u8> {
        Vec::from(WindowsGitPath::from(path))
    }

    fn path_from_bytes(bytes: &[u8]) -> PathBuf {
        PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
    }

    fn index_path_spec(target: &Path) -> OsString {
        WindowsGitPath::from(target).index_path_spec()
    }

    fn rename_exclusive(source: &Path, destination: &Path) -> io::Result<()> {
        let src_wide = WindowsWidePath::from(source);
        let dst_wide = WindowsWidePath::from(destination);
        let ok = unsafe { MoveFileExW(src_wide.0.as_ptr(), dst_wide.0.as_ptr(), 0) };
        if ok != 0 {
            return Ok(());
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

impl Overlapped {
    fn zeroed() -> Self {
        Self {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            event: std::ptr::null_mut(),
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
