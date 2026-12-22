use std::fs::Metadata;
use std::io;
use std::path::Path;

pub struct LocalFs;

impl LocalFs {
    pub const MAX_CONFIG_READ_BYTES: u64 = 2 * 1024 * 1024;

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        vmux_path::BoundedFile::read_regular(path, Self::MAX_CONFIG_READ_BYTES)
    }

    pub fn read_bounded_regular_to_string(path: &Path, max_bytes: u64) -> io::Result<String> {
        vmux_path::BoundedFile::read_following_symlinks_to_string(path, max_bytes)
    }

    pub fn read_to_string(path: &Path) -> io::Result<String> {
        vmux_path::BoundedFile::read_regular_to_string(path, Self::MAX_CONFIG_READ_BYTES)
    }

    pub fn symlink_metadata(path: &Path) -> io::Result<Metadata> {
        std::fs::symlink_metadata(path)
    }

    pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    pub fn remove_file(path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
        if path.parent().is_none() {
            return Err("MCP credential path has no parent".into());
        }
        vmux_path::AtomicFile::write_private(path, bytes).map_err(|err| err.to_string())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn local_fs_read_rejects_fifo_symlink_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let regular = dir.path().join("creds.json");
        std::fs::write(&regular, b"{}").unwrap();
        assert_eq!(LocalFs::read(&regular).unwrap(), b"{}");

        let link = dir.path().join("link.json");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert!(LocalFs::read(&link).is_err());

        let fifo = dir.path().join("pipe.json");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(LocalFs::read(&fifo).is_err());

        let oversized = dir.path().join("huge.json");
        std::fs::write(
            &oversized,
            vec![b'a'; LocalFs::MAX_CONFIG_READ_BYTES as usize + 1],
        )
        .unwrap();
        assert!(LocalFs::read(&oversized).is_err());
    }
}
