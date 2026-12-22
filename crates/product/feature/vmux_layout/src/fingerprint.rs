use std::path::{Path, PathBuf};
use std::time::SystemTime;

use vmux_git::worktree::CheckoutInfo;
use vmux_job::Job;
use vmux_path::BoundedFile;

use crate::platform::{Host, LayoutPlatform};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PathFingerprint {
    len: u64,
    modified: Option<SystemTime>,
    identity: Option<(u64, u64)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CheckoutFingerprint {
    dot_git: PathFingerprint,
    admin_dir: PathBuf,
    common_dir: PathBuf,
    commondir: Option<Vec<u8>>,
    gitdir: Option<Vec<u8>>,
    head: Option<Vec<u8>>,
}

impl PathFingerprint {
    pub(crate) fn read(path: &Path) -> Option<Self> {
        ReadPathFingerprintJob(path.to_path_buf()).run()
    }
}

impl CheckoutFingerprint {
    pub(crate) fn read(info: &CheckoutInfo) -> Option<Self> {
        ReadCheckoutFingerprintJob(info.clone()).run()
    }
}

#[derive(Clone)]
struct ReadPathFingerprintJob(PathBuf);

impl Job for ReadPathFingerprintJob {
    type Output = Option<PathFingerprint>;

    fn run(self) -> Self::Output {
        let metadata = std::fs::symlink_metadata(&self.0).ok()?;
        Some(PathFingerprint {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            identity: Host::metadata_identity(&metadata),
        })
    }
}

#[derive(Clone)]
struct ReadCheckoutFingerprintJob(CheckoutInfo);

impl Job for ReadCheckoutFingerprintJob {
    type Output = Option<CheckoutFingerprint>;

    fn run(self) -> Self::Output {
        let dot_git_path = self.0.root.join(".git");
        let dot_git = PathFingerprint::read(&dot_git_path)?;
        let admin_dir = Self::git_admin_dir(&self.0.root)?;
        let commondir = Self::read_regular_bytes(&admin_dir.join("commondir"));
        let gitdir = Self::read_regular_bytes(&admin_dir.join("gitdir"));
        let head = Self::read_regular_bytes(&admin_dir.join("HEAD"));
        let common_dir = match commondir.as_deref() {
            Some(bytes) => {
                let value = std::str::from_utf8(bytes).ok()?.trim();
                let path = PathBuf::from(value);
                let path = if path.is_absolute() {
                    path
                } else {
                    admin_dir.join(path)
                };
                std::fs::canonicalize(&path).ok()?
            }
            None => admin_dir.clone(),
        };
        if common_dir != self.0.common_dir {
            return None;
        }
        Some(CheckoutFingerprint {
            dot_git,
            admin_dir,
            common_dir,
            commondir,
            gitdir,
            head,
        })
    }
}

impl ReadCheckoutFingerprintJob {
    const MAX_GIT_META_BYTES: u64 = 64 * 1024;

    fn read_regular_bytes(path: &Path) -> Option<Vec<u8>> {
        BoundedFile::read_regular(path, Self::MAX_GIT_META_BYTES).ok()
    }

    fn git_admin_dir(root: &Path) -> Option<PathBuf> {
        let dot_git = root.join(".git");
        let metadata = std::fs::symlink_metadata(&dot_git).ok()?;
        if metadata.file_type().is_symlink() {
            return None;
        }
        if metadata.is_dir() {
            return std::fs::canonicalize(&dot_git).ok();
        }
        if !metadata.is_file() {
            return None;
        }
        let bytes = Self::read_regular_bytes(&dot_git)?;
        let contents = String::from_utf8(bytes).ok()?;
        let path = PathBuf::from(contents.strip_prefix("gitdir:")?.trim());
        let path = if path.is_absolute() {
            path
        } else {
            root.join(path)
        };
        std::fs::canonicalize(&path).ok()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn read_regular_bytes_rejects_fifo_and_symlink_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("HEAD");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(ReadCheckoutFingerprintJob::read_regular_bytes(&fifo), None);

        let real = dir.path().join("real");
        std::fs::write(&real, b"ref: refs/heads/main\n").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(ReadCheckoutFingerprintJob::read_regular_bytes(&link), None);
        assert_eq!(
            ReadCheckoutFingerprintJob::read_regular_bytes(&real).as_deref(),
            Some(b"ref: refs/heads/main\n".as_slice())
        );
    }
}
