use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use crate::platform::{ExclusiveLockAttempt, RegularReadFlags};

pub(crate) struct LocalCommand(Command);

impl LocalCommand {
    pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
        Self(Command::new(program)).0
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

pub(crate) struct CheckoutStorage(PathBuf);

impl CheckoutStorage {
    pub(crate) fn lsof_command(directory: impl AsRef<Path>, arguments: &[String]) -> Command {
        let target = Self(directory.as_ref().to_path_buf());
        let mut command = Command::new("lsof");
        command.current_dir(&target.0).args(arguments);
        command
    }

    pub(crate) fn open_directory(path: impl AsRef<Path>) -> Result<(Arc<File>, Metadata), String> {
        let target = Self(path.as_ref().to_path_buf());
        OpenOptions::new()
            .read(true)
            .open(&target.0)
            .and_then(|file| file.metadata().map(|metadata| (Arc::new(file), metadata)))
            .map_err(|error| error.to_string())
    }

    pub(crate) fn acquire_lock(path: impl AsRef<Path>) -> Result<Option<Arc<File>>, String> {
        let target = Self(path.as_ref().join("vmux-worktrees.lock"));
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&target.0)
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

    pub(crate) fn write_journal(
        path: impl AsRef<Path>,
        staging: impl AsRef<Path>,
        bytes: &[u8],
    ) -> Result<(), String> {
        let target = Self(path.as_ref().to_path_buf());
        let staging = staging.as_ref();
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
        if let Err(error) = fs::rename(staging, &target.0) {
            let _ = fs::remove_file(staging);
            return Err(error.to_string());
        }
        let directory = target
            .0
            .parent()
            .ok_or_else(|| "journal has no parent directory".to_string())?;
        OpenOptions::new()
            .read(true)
            .open(directory)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn remove_file_if_exists(path: impl AsRef<Path>) -> Result<(), String> {
        let target = Self(path.as_ref().to_path_buf());
        match fs::remove_file(&target.0) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}
