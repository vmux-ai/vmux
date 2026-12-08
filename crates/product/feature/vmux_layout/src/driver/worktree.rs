use std::fs::OpenOptions;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use vmux_git::worktree::CheckoutInfo;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PathFingerprint {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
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
        let metadata = std::fs::symlink_metadata(path).ok()?;
        Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            device: metadata.dev(),
            #[cfg(unix)]
            inode: metadata.ino(),
        })
    }
}

impl CheckoutFingerprint {
    const MAX_GIT_META_BYTES: u64 = 64 * 1024;

    pub(crate) fn read(info: &CheckoutInfo) -> Option<Self> {
        let dot_git_path = info.root.join(".git");
        let dot_git = PathFingerprint::read(&dot_git_path)?;
        let admin_dir = Self::git_admin_dir(&info.root)?;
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
        if common_dir != info.common_dir {
            return None;
        }
        Some(Self {
            dot_git,
            admin_dir,
            common_dir,
            commondir,
            gitdir,
            head,
        })
    }

    fn read_regular_bytes(path: &Path) -> Option<Vec<u8>> {
        let metadata = std::fs::symlink_metadata(path).ok()?;
        if metadata.file_type().is_symlink()
            || !metadata.file_type().is_file()
            || metadata.len() > Self::MAX_GIT_META_BYTES
        {
            return None;
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path).ok()?;
        let opened = file.metadata().ok()?;
        if !opened.file_type().is_file() || opened.len() > Self::MAX_GIT_META_BYTES {
            return None;
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(Self::MAX_GIT_META_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > Self::MAX_GIT_META_BYTES {
            return None;
        }
        Some(bytes)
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
        assert_eq!(CheckoutFingerprint::read_regular_bytes(&fifo), None);

        let real = dir.path().join("real");
        std::fs::write(&real, b"ref: refs/heads/main\n").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(CheckoutFingerprint::read_regular_bytes(&link), None);
        assert_eq!(
            CheckoutFingerprint::read_regular_bytes(&real).as_deref(),
            Some(b"ref: refs/heads/main\n".as_slice())
        );
    }
}
