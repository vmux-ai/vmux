use std::path::{Path, PathBuf};
use std::str;
use std::time::SystemTime;

use vmux_path::{BoundedFile, CanonicalPath, LinkMetadata};

use crate::platform::FileIdentity;

use super::CheckoutInfo;

const MAX_GIT_META_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathFingerprint {
    len: u64,
    modified: Option<SystemTime>,
    identity: Option<(u64, u64)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckoutFingerprint {
    dot_git: PathFingerprint,
    admin_dir: PathBuf,
    common_dir: PathBuf,
    commondir: Option<Vec<u8>>,
    gitdir: Option<Vec<u8>>,
    head: Option<Vec<u8>>,
}

impl PathFingerprint {
    pub fn read(path: &Path) -> Option<Self> {
        Self::try_from(path).ok()
    }
}

impl TryFrom<&Path> for PathFingerprint {
    type Error = ();

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let metadata = LinkMetadata::try_from(path).map_err(|_| ())?.0;
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            identity: FileIdentity::from(&metadata).0,
        })
    }
}

struct GitMetaBytes(Vec<u8>);

impl TryFrom<&Path> for GitMetaBytes {
    type Error = ();

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        BoundedFile::read_regular(path, MAX_GIT_META_BYTES)
            .map(Self)
            .map_err(|_| ())
    }
}

struct GitAdminDir(PathBuf);

impl TryFrom<&Path> for GitAdminDir {
    type Error = ();

    fn try_from(root: &Path) -> Result<Self, Self::Error> {
        let dot_git = root.join(".git");
        let metadata = LinkMetadata::try_from(dot_git.as_path()).map_err(|_| ())?.0;
        if metadata.file_type().is_symlink() {
            return Err(());
        }
        if metadata.is_dir() {
            return CanonicalPath::try_from(dot_git.as_path())
                .map(|path| Self(path.0))
                .map_err(|_| ());
        }
        if !metadata.is_file() {
            return Err(());
        }
        let bytes = GitMetaBytes::try_from(dot_git.as_path())?.0;
        let contents = String::from_utf8(bytes).map_err(|_| ())?;
        let path = PathBuf::from(contents.strip_prefix("gitdir:").ok_or(())?.trim());
        let path = if path.is_absolute() {
            path
        } else {
            root.join(path)
        };
        CanonicalPath::try_from(path.as_path())
            .map(|path| Self(path.0))
            .map_err(|_| ())
    }
}

impl CheckoutFingerprint {
    pub fn read(info: &CheckoutInfo) -> Option<Self> {
        Self::try_from(info).ok()
    }
}

impl TryFrom<&CheckoutInfo> for CheckoutFingerprint {
    type Error = ();

    fn try_from(info: &CheckoutInfo) -> Result<Self, Self::Error> {
        let dot_git_path = info.root.join(".git");
        let dot_git = PathFingerprint::try_from(dot_git_path.as_path())?;
        let admin_dir = GitAdminDir::try_from(info.root.as_path())?.0;
        let commondir = GitMetaBytes::try_from(admin_dir.join("commondir").as_path())
            .ok()
            .map(|bytes| bytes.0);
        let gitdir = GitMetaBytes::try_from(admin_dir.join("gitdir").as_path())
            .ok()
            .map(|bytes| bytes.0);
        let head = GitMetaBytes::try_from(admin_dir.join("HEAD").as_path())
            .ok()
            .map(|bytes| bytes.0);
        let common_dir = match commondir.as_deref() {
            Some(bytes) => {
                let value = str::from_utf8(bytes).map_err(|_| ())?.trim();
                let path = PathBuf::from(value);
                let path = if path.is_absolute() {
                    path
                } else {
                    admin_dir.join(path)
                };
                CanonicalPath::try_from(path.as_path()).map_err(|_| ())?.0
            }
            None => admin_dir.clone(),
        };
        if common_dir != info.common_dir {
            return Err(());
        }
        Ok(Self {
            dot_git,
            admin_dir,
            common_dir,
            commondir,
            gitdir,
            head,
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::CString;
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn read_regular_bytes_rejects_fifo_and_symlink_without_blocking() {
        let dir = vmux_test::TestTempDir::new("vmux-worktree-fingerprint").unwrap();
        let fifo = dir.path().join("HEAD");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(GitMetaBytes::try_from(fifo.as_path()).is_err());

        let real = dir.path().join("real");
        fs::write(&real, b"ref: refs/heads/main\n").unwrap();
        let link = dir.path().join("link");
        symlink(&real, &link).unwrap();
        assert!(GitMetaBytes::try_from(link.as_path()).is_err());
        assert_eq!(
            GitMetaBytes::try_from(real.as_path())
                .ok()
                .map(|b| b.0)
                .as_deref(),
            Some(b"ref: refs/heads/main\n".as_slice())
        );
    }
}
