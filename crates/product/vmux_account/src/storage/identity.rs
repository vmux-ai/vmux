use std::fs;
use std::io;
use std::path::Path;

use vmux_path::{AtomicFile, BoundedFile, FileLock};

pub(crate) struct InstallationIdentityFile<'a>(pub(crate) &'a Path);

impl TryFrom<InstallationIdentityFile<'_>> for Option<Vec<u8>> {
    type Error = io::Error;

    fn try_from(file: InstallationIdentityFile<'_>) -> Result<Self, Self::Error> {
        let parent = file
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
        let bytes = BoundedFile::read_optional_regular(file.0, 128)?;
        if bytes.is_some() {
            BoundedFile::sync_regular(file.0)?;
        }
        Ok(bytes)
    }
}

pub(crate) struct InstallationIdentityWrite<'a>(pub(crate) &'a Path, pub(crate) &'a str);

impl TryFrom<InstallationIdentityWrite<'_>> for bool {
    type Error = io::Error;

    fn try_from(
        InstallationIdentityWrite(path, identity): InstallationIdentityWrite<'_>,
    ) -> Result<Self, Self::Error> {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("installation identity needs a parent"))?;
        let lock = FileLock::open_regular(parent.join("installation.lock"))?;
        FileLock::lock_exclusive(&lock)?;
        let _lock = lock;
        match fs::symlink_metadata(path) {
            Ok(_) => return Ok(false),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        AtomicFile::write(path, identity.as_bytes())?;
        Ok(true)
    }
}
