use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use super::file::RemoteFileText;
use crate::platform::NonblockingLockFlags;

pub(crate) struct ServiceFs<'a>(pub(crate) &'a Path);

impl ServiceFs<'_> {
    pub(crate) fn read_to_string(&self) -> io::Result<String> {
        RemoteFileText::try_from(self.0).map(|text| text.0)
    }

    pub(crate) fn write(&self, contents: impl AsRef<[u8]>) -> io::Result<()> {
        vmux_path::AtomicFile::write(self.0, contents.as_ref())
    }

    pub(crate) fn remove_file(&self) -> io::Result<()> {
        fs::remove_file(self.0)
    }

    pub(crate) fn read_dir_paths(&self) -> io::Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(self.0)? {
            paths.push(entry?.path());
        }
        Ok(paths)
    }

    pub(crate) fn open_nonblocking_lock(&self) -> io::Result<Option<File>> {
        let mut options = OpenOptions::new();
        options.read(true).write(true);
        let _ = NonblockingLockFlags::from(&mut options);
        match options.open(self.0) {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

pub(crate) struct ServiceLockFile<'a>(pub(crate) &'a File);

impl ServiceLockFile<'_> {
    pub(crate) fn is_file(&self) -> io::Result<bool> {
        Ok(self.0.metadata()?.is_file())
    }

    pub(crate) fn try_lock_and_unlock(&self) -> io::Result<bool> {
        match self.0.try_lock() {
            Ok(()) => {
                self.0.unlock()?;
                Ok(true)
            }
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}
