use std::ffi::CString;
use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::GitPlatform;
use crate::core::repository::GitError;

pub(crate) struct Host;

impl GitPlatform for Host {
    fn configure_command(_command: &mut Command) {}

    fn git_executable() -> OsString {
        OsString::from("git")
    }

    #[cfg(feature = "ui")]
    fn gh_executable() -> OsString {
        OsString::from("gh")
    }

    fn metadata_identity(metadata: &Metadata) -> (u64, u64) {
        (metadata.dev(), metadata.ino())
    }

    fn file_identity(metadata: &Metadata) -> Option<(u64, u64)> {
        Some((metadata.dev(), metadata.ino()))
    }

    fn metadata_marker(metadata: &Metadata) -> (u64, u64, u64, i64, i64) {
        if metadata.is_file() {
            return (
                metadata.dev(),
                metadata.ino(),
                metadata.len(),
                metadata.mtime(),
                metadata.mtime_nsec(),
            );
        }
        (metadata.dev(), metadata.ino(), 0, 0, 0)
    }

    fn lock_worktree_file(file: &File) -> Result<(), GitError> {
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(GitError(format!(
                "failed to acquire worktree lock: {}",
                io::Error::last_os_error()
            )));
        }
        Ok(())
    }

    fn unlock_worktree_file(file: &File) {
        let _ = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
    }

    fn try_lock_exclusive(file: &File) -> io::Result<bool> {
        loop {
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                return Ok(true);
            }
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(false);
            }
            return Err(error);
        }
    }

    fn file_descriptor_id(file: &File) -> Option<String> {
        Some(file.as_raw_fd().to_string())
    }

    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    fn path_bytes(path: &Path) -> Vec<u8> {
        path.as_os_str().as_bytes().to_vec()
    }

    fn path_from_bytes(bytes: &[u8]) -> PathBuf {
        PathBuf::from(OsString::from_vec(bytes.to_vec()))
    }

    fn index_path_spec(target: &Path) -> OsString {
        let mut bytes = vec![b':'];
        bytes.extend_from_slice(target.as_os_str().as_bytes());
        OsString::from_vec(bytes)
    }

    fn rename_exclusive(source: &Path, destination: &Path) -> io::Result<()> {
        let source = CString::new(source.as_os_str().as_bytes()).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "path contains a null byte")
        })?;
        let destination = CString::new(destination.as_os_str().as_bytes()).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "path contains a null byte")
        })?;
        #[cfg(target_os = "macos")]
        let result =
            unsafe { libc::renamex_np(source.as_ptr(), destination.as_ptr(), libc::RENAME_EXCL) };
        #[cfg(target_os = "linux")]
        let result = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                libc::AT_FDCWD,
                source.as_ptr(),
                libc::AT_FDCWD,
                destination.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if result == 0 {
            return Ok(());
        }
        Err(io::Error::last_os_error())
    }
}
