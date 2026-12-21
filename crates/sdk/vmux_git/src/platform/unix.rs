#[cfg(feature = "host")]
use std::ffi::CString;
use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use crate::core::repository::GitError;

pub(super) struct UnixHost;

pub(super) trait UnixGitPlatform {
    fn metadata_identity(metadata: &Metadata) -> (u64, u64);

    fn metadata_marker(metadata: &Metadata) -> (u64, u64, u64, i64, i64);

    fn lock_worktree_file(file: &File) -> Result<(), GitError>;

    fn unlock_worktree_file(file: &File);

    fn apply_regular_read_flags(options: &mut OpenOptions);

    fn configure_process_group(command: &mut Command);

    fn kill_process_group(child: &mut Child);

    fn path_bytes(path: &Path) -> Vec<u8>;

    fn path_from_bytes(bytes: &[u8]) -> PathBuf;

    fn index_path_spec(target: &Path) -> OsString;

    #[cfg(feature = "host")]
    fn path_argument(path: &Path) -> io::Result<CString>;
}

impl UnixGitPlatform for UnixHost {
    fn metadata_identity(metadata: &Metadata) -> (u64, u64) {
        (metadata.dev(), metadata.ino())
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

    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    fn configure_process_group(command: &mut Command) {
        command.process_group(0);
    }

    fn kill_process_group(child: &mut Child) {
        let pid = child.id() as libc::pid_t;
        if pid > 0 {
            let _ = unsafe { libc::killpg(pid, libc::SIGKILL) };
        }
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

    #[cfg(feature = "host")]
    fn path_argument(path: &Path) -> io::Result<CString> {
        CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains a null byte"))
    }
}
