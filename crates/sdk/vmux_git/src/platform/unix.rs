use std::ffi::{CString, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(feature = "ui")]
use super::GhExecutable;
use super::{
    ConfiguredCommand, ExclusiveLockAttempt, ExclusiveRename, FileDescriptorId, FileIdentity,
    GitExecutable, IndexPathSpec, MetadataIdentity, MetadataMarker, PlatformPath,
    PlatformPathBytes, PlatformQuery, RegularReadFlags, WorktreeFileLocked, WorktreeFileUnlocked,
};
use crate::core::repository::GitError;

impl From<&mut Command> for ConfiguredCommand {
    fn from(_command: &mut Command) -> Self {
        Self(())
    }
}

impl From<PlatformQuery> for GitExecutable {
    fn from(_: PlatformQuery) -> Self {
        Self(OsString::from("git"))
    }
}

#[cfg(feature = "ui")]
impl From<PlatformQuery> for GhExecutable {
    fn from(_: PlatformQuery) -> Self {
        Self(OsString::from("gh"))
    }
}

impl From<&Metadata> for MetadataIdentity {
    fn from(metadata: &Metadata) -> Self {
        Self((metadata.dev(), metadata.ino()))
    }
}

impl From<&Metadata> for FileIdentity {
    fn from(metadata: &Metadata) -> Self {
        Self(Some((metadata.dev(), metadata.ino())))
    }
}

impl From<&Metadata> for MetadataMarker {
    fn from(metadata: &Metadata) -> Self {
        if metadata.is_file() {
            return Self((
                metadata.dev(),
                metadata.ino(),
                metadata.len(),
                metadata.mtime(),
                metadata.mtime_nsec(),
            ));
        }
        Self((metadata.dev(), metadata.ino(), 0, 0, 0))
    }
}

impl TryFrom<&File> for WorktreeFileLocked {
    type Error = GitError;

    fn try_from(file: &File) -> Result<Self, Self::Error> {
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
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
        let _ = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
        Self(())
    }
}

impl TryFrom<&File> for ExclusiveLockAttempt {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        loop {
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                return Ok(Self(true));
            }
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(Self(false));
            }
            return Err(error);
        }
    }
}

impl From<&File> for FileDescriptorId {
    fn from(file: &File) -> Self {
        Self(Some(file.as_raw_fd().to_string()))
    }
}

impl From<&mut OpenOptions> for RegularReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

impl From<&Path> for PlatformPathBytes {
    fn from(path: &Path) -> Self {
        Self(path.as_os_str().as_bytes().to_vec())
    }
}

impl From<&[u8]> for PlatformPath {
    fn from(bytes: &[u8]) -> Self {
        Self(PathBuf::from(OsString::from_vec(bytes.to_vec())))
    }
}

impl From<&Path> for IndexPathSpec {
    fn from(target: &Path) -> Self {
        let mut bytes = vec![b':'];
        bytes.extend_from_slice(target.as_os_str().as_bytes());
        Self(OsString::from_vec(bytes))
    }
}

impl TryFrom<(&Path, &Path)> for ExclusiveRename {
    type Error = io::Error;

    fn try_from((source, destination): (&Path, &Path)) -> io::Result<Self> {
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
            return Ok(Self(()));
        }
        Err(io::Error::last_os_error())
    }
}
