use std::fs::{self, File, Metadata, OpenOptions, ReadDir};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::platform::PreviewOpenPrepared;

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        let target = Self(path.as_ref().to_path_buf());
        fs::create_dir_all(&target.0)
    }

    pub(crate) fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        let target = Self(path.as_ref().to_path_buf());
        fs::remove_dir_all(&target.0)
    }

    pub(crate) fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        let target = Self(path.as_ref().to_path_buf());
        fs::metadata(&target.0)
    }

    pub(crate) fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        let target = Self(path.as_ref().to_path_buf());
        fs::symlink_metadata(&target.0)
    }

    pub(crate) fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
        let target = Self(path.as_ref().to_path_buf());
        fs::read_dir(&target.0)
    }

    pub(crate) fn open_preview(path: impl AsRef<Path>) -> io::Result<Option<File>> {
        let target = Self(path.as_ref().to_path_buf());
        let mut options = OpenOptions::new();
        options.read(true);
        if !PreviewOpenPrepared::from((target.0.as_path(), &mut options)).0 {
            return Ok(None);
        }
        options.open(&target.0).map(Some)
    }

    pub(crate) fn docker_command(args: &[&str]) -> Command {
        let program = Self(PathBuf::from("docker"));
        let mut command = Command::new(&program.0);
        command.args(args);
        command
    }
}
