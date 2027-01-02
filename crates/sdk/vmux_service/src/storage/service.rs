use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use super::file::RemoteFileText;
use crate::platform::NonblockingLockFlags;

pub(crate) struct ServiceFs<'a>(pub(crate) &'a Path);

impl TryFrom<ServiceFs<'_>> for String {
    type Error = io::Error;

    fn try_from(fs: ServiceFs<'_>) -> io::Result<Self> {
        RemoteFileText::try_from(fs.0).map(|text| text.0)
    }
}

pub(crate) type ServiceWriteFn<'a> = Box<dyn FnOnce(&[u8]) -> io::Result<()> + 'a>;

impl<'a> From<ServiceFs<'a>> for ServiceWriteFn<'a> {
    fn from(fs: ServiceFs<'a>) -> Self {
        Box::new(move |contents| vmux_path::AtomicPublication::from((fs.0, contents)).result)
    }
}

impl TryFrom<ServiceFs<'_>> for () {
    type Error = io::Error;

    fn try_from(target: ServiceFs<'_>) -> io::Result<Self> {
        fs::remove_file(target.0)
    }
}

impl TryFrom<ServiceFs<'_>> for Vec<PathBuf> {
    type Error = io::Error;

    fn try_from(target: ServiceFs<'_>) -> io::Result<Self> {
        let mut paths = Self::new();
        for entry in fs::read_dir(target.0)? {
            paths.push(entry?.path());
        }
        Ok(paths)
    }
}

impl TryFrom<ServiceFs<'_>> for Option<File> {
    type Error = io::Error;

    fn try_from(target: ServiceFs<'_>) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true).write(true);
        let _ = NonblockingLockFlags::from(&mut options);
        match options.open(target.0) {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

pub(crate) struct ServiceLockFile<'a>(pub(crate) &'a File);

impl TryFrom<ServiceLockFile<'_>> for bool {
    type Error = io::Error;

    fn try_from(lock: ServiceLockFile<'_>) -> io::Result<Self> {
        match lock.0.try_lock() {
            Ok(()) => {
                lock.0.unlock()?;
                Ok(true)
            }
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}
