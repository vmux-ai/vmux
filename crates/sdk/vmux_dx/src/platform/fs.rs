use std::fs::{self, File, Metadata, OpenOptions, ReadDir};
use std::io;
use std::path::{Path, PathBuf};

use super::DxPlatform;

pub(crate) trait PlatformFs: DxPlatform {
    fn create_dir(path: impl AsRef<Path>) -> io::Result<()> {
        fs::create_dir(path)
    }

    fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    #[cfg(feature = "development")]
    fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        fs::remove_dir_all(path)
    }

    #[cfg(feature = "development")]
    fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        fs::rename(from, to)
    }

    #[cfg(feature = "development")]
    fn copy_file(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<u64> {
        fs::copy(from, to)
    }

    fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
        fs::read_dir(path)
    }

    #[cfg(feature = "development")]
    fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        fs::metadata(path)
    }

    fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        fs::symlink_metadata(path)
    }

    fn read_link(path: impl AsRef<Path>) -> io::Result<PathBuf> {
        fs::read_link(path)
    }

    fn hard_link(original: impl AsRef<Path>, link: impl AsRef<Path>) -> io::Result<()> {
        fs::hard_link(original, link)
    }

    #[cfg(feature = "development")]
    fn open_read(path: impl AsRef<Path>) -> io::Result<File> {
        OpenOptions::new().read(true).open(path)
    }

    fn open_read_nofollow_nonblock(path: impl AsRef<Path>) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true);
        Self::apply_nofollow_nonblock(&mut options);
        options.open(path)
    }

    #[cfg(feature = "development")]
    fn open_read_nonblock_cloexec(path: impl AsRef<Path>) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true);
        Self::apply_nonblock_cloexec(&mut options);
        options.open(path)
    }

    #[cfg(feature = "development")]
    fn open_lock_nofollow(path: impl AsRef<Path>) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(false);
        Self::apply_nofollow_nonblock(&mut options);
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "lock path must be a regular file",
            ));
        }
        Ok(file)
    }

    fn file_metadata(file: &File) -> io::Result<Metadata> {
        file.metadata()
    }

    #[cfg(feature = "development")]
    fn open_append(path: impl AsRef<Path>) -> io::Result<File> {
        OpenOptions::new().append(true).open(path)
    }
}

impl PlatformFs for super::Host {}
