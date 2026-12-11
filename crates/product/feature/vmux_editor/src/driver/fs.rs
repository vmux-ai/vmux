use std::fs::{DirEntry, Metadata, OpenOptions};
use std::path::Path;

pub(crate) struct EditorFsIo;

impl EditorFsIo {
    pub(crate) fn read_bounded_regular(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<Option<Vec<u8>>> {
        match vmux_path::BoundedFile::read_following_symlinks(path, max_bytes) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn read_bounded_utf8(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<String> {
        vmux_path::BoundedFile::read_following_symlinks_to_string(path, max_bytes)
    }

    pub(crate) fn read_bounded_regular_utf8(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<String> {
        vmux_path::BoundedFile::read_regular_to_string(path, max_bytes)
    }

    pub(crate) fn write(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        vmux_path::AtomicFile::write(path.as_ref(), contents.as_ref())
    }

    pub(crate) fn create_dir(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::create_dir(path)
    }

    pub(crate) fn remove_file(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::remove_file(path)
    }

    pub(crate) fn remove_dir_all(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::remove_dir_all(path)
    }

    pub(crate) fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::rename(from, to)
    }

    pub(crate) fn create_new(path: impl AsRef<Path>) -> std::io::Result<()> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map(|_| ())
    }

    pub(crate) fn read_dir(
        path: impl AsRef<Path>,
    ) -> std::io::Result<Vec<std::io::Result<DirEntry>>> {
        Ok(std::fs::read_dir(path)?.collect())
    }

    pub(crate) fn metadata(path: impl AsRef<Path>) -> std::io::Result<Metadata> {
        std::fs::metadata(path)
    }

    pub(crate) fn symlink_metadata(path: impl AsRef<Path>) -> std::io::Result<Metadata> {
        std::fs::symlink_metadata(path)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn bounded_reads_reject_fifo_symlink_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe.txt");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(EditorFsIo::read_bounded_utf8(&fifo, 1024).is_err());
        assert!(EditorFsIo::read_bounded_regular_utf8(&fifo, 1024).is_err());

        let regular = dir.path().join("ok.txt");
        std::fs::write(&regular, "hello").unwrap();
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert!(EditorFsIo::read_bounded_regular_utf8(&link, 1024).is_err());
        assert!(EditorFsIo::read_bounded_utf8(&regular, 4).is_err());
        assert!(EditorFsIo::read_bounded_regular_utf8(&regular, 4).is_err());
        assert_eq!(
            EditorFsIo::read_bounded_regular_utf8(&regular, 5).unwrap(),
            "hello"
        );
    }
}
