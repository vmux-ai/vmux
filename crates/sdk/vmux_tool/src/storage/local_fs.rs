use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use crate::platform::{NofollowNonblockApplied, NonblockApplied};

pub struct LocalFs<'a>(pub &'a Path);

impl LocalFs<'_> {
    pub const MAX_CONFIG_READ_BYTES: u64 = 2 * 1024 * 1024;

    pub fn read(&self) -> io::Result<Vec<u8>> {
        vmux_path::BoundedFile::read_regular(self.0, Self::MAX_CONFIG_READ_BYTES)
    }

    pub fn read_bounded_regular_to_string(&self, max_bytes: u64) -> io::Result<String> {
        vmux_path::BoundedFile::read_following_symlinks_to_string(self.0, max_bytes)
    }

    pub fn read_to_string(&self) -> io::Result<String> {
        vmux_path::BoundedFile::read_regular_to_string(self.0, Self::MAX_CONFIG_READ_BYTES)
    }

    pub fn symlink_metadata(&self) -> io::Result<Metadata> {
        fs::symlink_metadata(self.0)
    }

    pub fn remove_file(&self) -> io::Result<()> {
        fs::remove_file(self.0)
    }

    pub fn write_private(&self, bytes: &[u8]) -> io::Result<()> {
        self.0
            .parent()
            .ok_or_else(|| io::Error::other("MCP credential path has no parent"))?;
        vmux_path::AtomicFile::write_private(self.0, bytes)
    }
}

pub(crate) struct IoFs {
    pub(crate) path: PathBuf,
    pub(crate) nofollow: bool,
}

impl TryFrom<&IoFs> for PathBuf {
    type Error = io::Error;

    fn try_from(target: &IoFs) -> io::Result<Self> {
        fs::read_link(&target.path)
    }
}

impl TryFrom<IoFs> for File {
    type Error = io::Error;

    fn try_from(target: IoFs) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        if target.nofollow {
            let _ = NofollowNonblockApplied::from(&mut options);
        } else {
            let _ = NonblockApplied::from(&mut options);
        }
        options.open(&target.path)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::CString;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn local_fs_read_rejects_fifo_symlink_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let regular = dir.path().join("creds.json");
        fs::write(&regular, b"{}").unwrap();
        assert_eq!(LocalFs(&regular).read().unwrap(), b"{}");

        let link = dir.path().join("link.json");
        symlink(&regular, &link).unwrap();
        assert!(LocalFs(&link).read().is_err());

        let fifo = dir.path().join("pipe.json");
        let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(LocalFs(&fifo).read().is_err());

        let oversized = dir.path().join("huge.json");
        fs::write(
            &oversized,
            vec![b'a'; LocalFs::MAX_CONFIG_READ_BYTES as usize + 1],
        )
        .unwrap();
        assert!(LocalFs(&oversized).read().is_err());
    }
}
