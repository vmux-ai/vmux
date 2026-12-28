use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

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

    fn metadata_identity(_metadata: &Metadata) -> (u64, u64) {
        (0, 0)
    }

    fn file_identity(_metadata: &Metadata) -> Option<(u64, u64)> {
        None
    }

    fn metadata_marker(metadata: &Metadata) -> (u64, u64, u64, i64, i64) {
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
            return (0, 0, metadata.len(), secs, nanos);
        }
        (0, 0, 0, 0, 0)
    }

    fn lock_worktree_file(_file: &File) -> Result<(), GitError> {
        Ok(())
    }

    fn unlock_worktree_file(_file: &File) {}

    fn try_lock_exclusive(_file: &File) -> io::Result<bool> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "file locking unsupported on this platform",
        ))
    }

    fn file_descriptor_id(_file: &File) -> Option<String> {
        None
    }

    fn apply_regular_read_flags(_options: &mut OpenOptions) {}

    fn path_bytes(path: &Path) -> Vec<u8> {
        path.to_string_lossy().as_bytes().to_vec()
    }

    fn path_from_bytes(bytes: &[u8]) -> PathBuf {
        PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
    }

    fn index_path_spec(target: &Path) -> OsString {
        OsString::from(format!(":{}", target.to_string_lossy()))
    }

    fn rename_exclusive(_source: &Path, _destination: &Path) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "atomic repository provisioning is unsupported on this platform",
        ))
    }
}
