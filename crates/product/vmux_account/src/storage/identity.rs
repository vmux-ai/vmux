use std::fs;
use std::io;
use std::path::Path;

use vmux_path::{
    AtomicPublication, BlockingExclusiveFileLock, BoundedRegular, FileLock, RegularFileSynced,
};

pub(crate) struct InstallationIdentityFile<'a>(pub(crate) &'a Path);

impl TryFrom<InstallationIdentityFile<'_>> for Option<Vec<u8>> {
    type Error = io::Error;

    fn try_from(file: InstallationIdentityFile<'_>) -> Result<Self, Self::Error> {
        let parent = file
            .0
            .parent()
            .ok_or_else(|| io::Error::other("installation identity needs a parent"))?;
        let lock =
            FileLock::try_from((parent.join("installation.lock")).as_ref()).map(|lock| lock.0)?;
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
        let bytes = Option::<Vec<u8>>::try_from(BoundedRegular(file.0, 128))?;
        if bytes.is_some() {
            RegularFileSynced::try_from(file.0).map(|_| ())?;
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
        let lock =
            FileLock::try_from((parent.join("installation.lock")).as_ref()).map(|lock| lock.0)?;
        BlockingExclusiveFileLock::try_from(&lock).map(|_| ())?;
        let _lock = lock;
        match fs::symlink_metadata(path) {
            Ok(_) => return Ok(false),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        AtomicPublication::from((path, identity.as_bytes())).result?;
        Ok(true)
    }
}
