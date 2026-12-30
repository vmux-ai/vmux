use std::fs;
use std::io;
use std::path::Path;

use vmux_path::{AtomicFile, BoundedFile, FileLock};

pub(crate) struct InstallationIdentityFile<'a>(pub(crate) &'a Path);

impl InstallationIdentityFile<'_> {
    pub(crate) fn read(&self) -> io::Result<Option<Vec<u8>>> {
        let parent = self
            .0
            .parent()
            .ok_or_else(|| io::Error::other("installation identity needs a parent"))?;
        let lock = FileLock::open_regular(parent.join("installation.lock"))?;
        loop {
            match lock.lock_shared() {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                result => {
                    result?;
                    break;
                }
            }
        }
        let _lock = lock;
        let bytes = BoundedFile::read_optional_regular(self.0, 128)?;
        if bytes.is_some() {
            BoundedFile::sync_regular(self.0)?;
        }
        Ok(bytes)
    }

    pub(crate) fn create_if_missing(&self, identity: &str) -> io::Result<bool> {
        let parent = self
            .0
            .parent()
            .ok_or_else(|| io::Error::other("installation identity needs a parent"))?;
        let lock = FileLock::open_regular(parent.join("installation.lock"))?;
        FileLock::lock_exclusive(&lock)?;
        let _lock = lock;
        match fs::symlink_metadata(self.0) {
            Ok(_) => return Ok(false),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        AtomicFile::write(self.0, identity.as_bytes())?;
        Ok(true)
    }
}
