use std::fs::DirEntry;
use std::path::Path;

pub(crate) struct ExtensionFsIo;

impl ExtensionFsIo {
    pub(crate) fn read(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    pub(crate) fn read_regular_bounded(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<Vec<u8>> {
        vmux_path::BoundedFile::read_regular(path, max_bytes)
    }

    pub(crate) fn read_to_string(path: impl AsRef<Path>) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }

    pub(crate) fn read_regular_utf8(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<String> {
        vmux_path::BoundedFile::read_regular_to_string(path, max_bytes)
    }

    pub(crate) fn write(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        std::fs::write(path, contents)
    }

    pub(crate) fn write_regular_atomic(
        path: impl AsRef<Path>,
        contents: impl AsRef<[u8]>,
    ) -> std::io::Result<()> {
        let path = path.as_ref();
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_file() => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "extension path must be a regular file",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        vmux_path::AtomicFile::write(path, contents.as_ref())
    }

    pub(crate) fn create_dir_all(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::create_dir_all(path)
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

    pub(crate) fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> std::io::Result<u64> {
        std::fs::copy(from, to)
    }

    pub(crate) fn read_dir(
        path: impl AsRef<Path>,
    ) -> std::io::Result<Vec<std::io::Result<DirEntry>>> {
        Ok(std::fs::read_dir(path)?.collect())
    }
}
