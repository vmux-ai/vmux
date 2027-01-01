use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::PathBuf;

use crate::platform::{NofollowNonblockApplied, NonblockApplied};

pub const MAX_CONFIG_READ_BYTES: u64 = 2 * 1024 * 1024;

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
        assert_eq!(
            Vec::<u8>::try_from(vmux_path::BoundedRegular(
                regular.as_ref(),
                MAX_CONFIG_READ_BYTES
            ))
            .unwrap(),
            b"{}"
        );

        let link = dir.path().join("link.json");
        symlink(&regular, &link).unwrap();
        assert!(
            Vec::<u8>::try_from(vmux_path::BoundedRegular(
                link.as_ref(),
                MAX_CONFIG_READ_BYTES
            ))
            .is_err()
        );

        let fifo = dir.path().join("pipe.json");
        let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(
            Vec::<u8>::try_from(vmux_path::BoundedRegular(
                fifo.as_ref(),
                MAX_CONFIG_READ_BYTES
            ))
            .is_err()
        );

        let oversized = dir.path().join("huge.json");
        fs::write(&oversized, vec![b'a'; MAX_CONFIG_READ_BYTES as usize + 1]).unwrap();
        assert!(
            Vec::<u8>::try_from(vmux_path::BoundedRegular(
                oversized.as_ref(),
                MAX_CONFIG_READ_BYTES
            ))
            .is_err()
        );
    }
}
