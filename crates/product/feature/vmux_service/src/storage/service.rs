use std::path::Path;

use super::file::RemoteFs;
use crate::platform::{Host, ServicePlatform};

pub(crate) struct ServiceFsIo;

impl ServiceFsIo {
    pub(crate) fn read_to_string(path: &Path) -> std::io::Result<String> {
        RemoteFs::read_to_string(path)
    }

    pub(crate) fn write(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        vmux_path::AtomicFile::write(path, contents.as_ref())
    }

    pub(crate) fn remove_file(path: &Path) -> std::io::Result<()> {
        std::fs::remove_file(path)
    }

    pub(crate) fn read_dir_paths(path: &Path) -> std::io::Result<Vec<std::path::PathBuf>> {
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(path)? {
            paths.push(entry?.path());
        }
        Ok(paths)
    }

    pub(crate) fn open_nonblocking_lock(path: &Path) -> std::io::Result<Option<std::fs::File>> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true);
        Host::apply_nonblocking_lock_flags(&mut options);
        match options.open(path) {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn lock_is_file(file: &std::fs::File) -> std::io::Result<bool> {
        Ok(file.metadata()?.is_file())
    }

    pub(crate) fn try_lock_and_unlock(file: &std::fs::File) -> std::io::Result<bool> {
        match file.try_lock() {
            Ok(()) => {
                file.unlock()?;
                Ok(true)
            }
            Err(std::fs::TryLockError::WouldBlock) => Ok(false),
            Err(std::fs::TryLockError::Error(error)) => Err(error),
        }
    }

    pub(crate) fn single_worker_runtime() -> vmux_ecs::TokioRuntime {
        vmux_ecs::TokioRuntime::new()
    }
}
