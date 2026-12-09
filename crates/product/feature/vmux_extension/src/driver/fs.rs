use std::fs::{DirEntry, File, Metadata, OpenOptions, Permissions};
use std::io::Read;
#[cfg(all(unix, feature = "host"))]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub(crate) struct ExtensionFsIo;

#[allow(dead_code)]
impl ExtensionFsIo {
    pub(crate) fn read(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    pub(crate) fn read_regular_bounded(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<Vec<u8>> {
        let path = path.as_ref();
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() || meta.len() > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "extension file is not a regular file within size limit",
            ));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(all(unix, feature = "host"))]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() || opened.len() > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "extension file is not a regular file within size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "extension file exceeds size limit",
            ));
        }
        Ok(bytes)
    }

    pub(crate) fn read_to_string(path: impl AsRef<Path>) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }

    pub(crate) fn read_regular_utf8(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<String> {
        let bytes = Self::read_regular_bounded(path, max_bytes)?;
        String::from_utf8(bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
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

    pub(crate) fn create_dir(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::create_dir(path)
    }

    pub(crate) fn create_dir_all(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::create_dir_all(path)
    }

    pub(crate) fn remove_file(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::remove_file(path)
    }

    pub(crate) fn remove_dir(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::remove_dir(path)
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

    pub(crate) fn open(path: impl AsRef<Path>) -> std::io::Result<File> {
        File::open(path)
    }

    pub(crate) fn create(path: impl AsRef<Path>) -> std::io::Result<File> {
        File::create(path)
    }

    pub(crate) fn open_options() -> OpenOptions {
        OpenOptions::new()
    }

    pub(crate) fn open_with(
        options: &OpenOptions,
        path: impl AsRef<Path>,
    ) -> std::io::Result<File> {
        options.open(path)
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

    pub(crate) fn set_permissions(
        path: impl AsRef<Path>,
        perm: Permissions,
    ) -> std::io::Result<()> {
        std::fs::set_permissions(path, perm)
    }

    #[cfg(unix)]
    pub(crate) fn symlink(
        original: impl AsRef<Path>,
        link: impl AsRef<Path>,
    ) -> std::io::Result<()> {
        std::os::unix::fs::symlink(original, link)
    }
}
