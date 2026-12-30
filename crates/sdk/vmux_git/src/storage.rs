use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use crate::platform::{ExclusiveLockAttempt, RegularReadFlags};

pub(crate) struct LocalCommand(pub(crate) Command);

impl<S: AsRef<OsStr>> From<S> for LocalCommand {
    fn from(program: S) -> Self {
        Self(Command::new(program))
    }
}

pub(crate) struct CheckoutRegularFile(pub(crate) Vec<u8>);

impl TryFrom<(&Path, usize)> for CheckoutRegularFile {
    type Error = String;

    fn try_from((path, max_bytes): (&Path, usize)) -> Result<Self, Self::Error> {
        let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err("checkout file must be a regular file".to_string());
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = RegularReadFlags::from(&mut options);
        let file = options.open(path).map_err(|error| error.to_string())?;
        let opened = file.metadata().map_err(|error| error.to_string())?;
        if !opened.file_type().is_file() {
            return Err("checkout file must be a regular file".to_string());
        }
        let mut bytes = Vec::new();
        file.take(max_bytes.saturating_add(1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        Ok(Self(bytes))
    }
}

impl TryFrom<(&Path, &Path, &[u8])> for CheckoutRegularFile {
    type Error = String;

    fn try_from((path, staging, bytes): (&Path, &Path, &[u8])) -> Result<Self, Self::Error> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(staging)
            .map_err(|error| error.to_string())?;
        let result = match file.write_all(bytes) {
            Ok(()) => file.sync_all(),
            Err(error) => Err(error),
        };
        drop(file);
        if let Err(error) = result {
            let _ = fs::remove_file(staging);
            return Err(error.to_string());
        }
        if let Err(error) = fs::rename(staging, path) {
            let _ = fs::remove_file(staging);
            return Err(error.to_string());
        }
        let directory = path
            .parent()
            .ok_or_else(|| "journal has no parent directory".to_string())?;
        OpenOptions::new()
            .read(true)
            .open(directory)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| error.to_string())?;
        Ok(Self(Vec::new()))
    }
}

pub(crate) struct CheckoutStorage(pub(crate) PathBuf);

impl From<CheckoutStorage> for Command {
    fn from(target: CheckoutStorage) -> Self {
        let mut command = Self::new("lsof");
        command.current_dir(&target.0);
        command
    }
}

impl TryFrom<CheckoutStorage> for (Arc<File>, Metadata) {
    type Error = String;

    fn try_from(target: CheckoutStorage) -> Result<Self, Self::Error> {
        OpenOptions::new()
            .read(true)
            .open(&target.0)
            .and_then(|file| file.metadata().map(|metadata| (Arc::new(file), metadata)))
            .map_err(|error| error.to_string())
    }
}

impl TryFrom<CheckoutStorage> for Option<Arc<File>> {
    type Error = String;

    fn try_from(target: CheckoutStorage) -> Result<Self, Self::Error> {
        let lock_path = target.0.join("vmux-worktrees.lock");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|error| error.to_string())?;
        if ExclusiveLockAttempt::try_from(&file)
            .map_err(|error| error.to_string())?
            .0
        {
            Ok(Some(Arc::new(file)))
        } else {
            Ok(None)
        }
    }
}

impl TryFrom<CheckoutStorage> for () {
    type Error = String;

    fn try_from(target: CheckoutStorage) -> Result<Self, Self::Error> {
        match fs::remove_file(&target.0) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}
