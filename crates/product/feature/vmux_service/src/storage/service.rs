use std::path::Path;

use super::file::RemoteFs;
use crate::platform::{Host, ServicePlatform};

pub(crate) struct ServiceFs<'a>(pub(crate) &'a Path);

impl ServiceFs<'_> {
    pub(crate) fn read_to_string(&self) -> std::io::Result<String> {
        RemoteFs::read_to_string(self.0)
    }

    pub(crate) fn write(&self, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        vmux_path::AtomicFile::write(self.0, contents.as_ref())
    }

    pub(crate) fn remove_file(&self) -> std::io::Result<()> {
        std::fs::remove_file(self.0)
    }

    pub(crate) fn read_dir_paths(&self) -> std::io::Result<Vec<std::path::PathBuf>> {
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(self.0)? {
            paths.push(entry?.path());
        }
        Ok(paths)
    }

    pub(crate) fn open_nonblocking_lock(&self) -> std::io::Result<Option<std::fs::File>> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true);
        Host::apply_nonblocking_lock_flags(&mut options);
        match options.open(self.0) {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

pub(crate) struct ServiceLockFile<'a>(pub(crate) &'a std::fs::File);

impl ServiceLockFile<'_> {
    pub(crate) fn is_file(&self) -> std::io::Result<bool> {
        Ok(self.0.metadata()?.is_file())
    }

    pub(crate) fn try_lock_and_unlock(&self) -> std::io::Result<bool> {
        match self.0.try_lock() {
            Ok(()) => {
                self.0.unlock()?;
                Ok(true)
            }
            Err(std::fs::TryLockError::WouldBlock) => Ok(false),
            Err(std::fs::TryLockError::Error(error)) => Err(error),
        }
    }
}
