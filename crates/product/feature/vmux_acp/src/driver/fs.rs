use std::fs::{File, Metadata, OpenOptions, ReadDir};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub(crate) struct ExternalFsIo;

impl ExternalFsIo {
    pub(crate) fn open(path: &Path) -> std::io::Result<File> {
        File::open(path)
    }

    pub(crate) fn open_regular_readonly(path: &Path) -> std::io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path must be a regular file",
            ));
        }
        Ok(file)
    }

    pub(crate) fn open_regular_lock(path: &Path) -> std::io::Result<File> {
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "lock path must be a regular file",
            ));
        }
        Ok(file)
    }

    pub(crate) fn file_metadata(file: &File) -> std::io::Result<Metadata> {
        file.metadata()
    }

    pub(crate) fn metadata(path: &Path) -> std::io::Result<Metadata> {
        std::fs::metadata(path)
    }

    pub(crate) fn symlink_metadata(path: &Path) -> std::io::Result<Metadata> {
        std::fs::symlink_metadata(path)
    }

    pub(crate) fn read_dir(path: &Path) -> std::io::Result<ReadDir> {
        std::fs::read_dir(path)
    }
}
