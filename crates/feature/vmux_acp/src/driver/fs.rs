use std::fs::{File, Metadata, ReadDir};
use std::path::Path;

pub(crate) struct ExternalFsIo;

impl ExternalFsIo {
    pub(crate) fn open(path: &Path) -> std::io::Result<File> {
        File::open(path)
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
