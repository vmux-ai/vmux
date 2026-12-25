use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        let target = Self(path.as_ref().to_path_buf());
        fs::create_dir_all(&target.0)
    }

    pub(crate) fn create_new_file(path: impl AsRef<Path>) -> io::Result<File> {
        let target = Self(path.as_ref().to_path_buf());
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target.0)
    }
}

pub(crate) struct LocalCommand(Command);

impl LocalCommand {
    pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
        Self(Command::new(program)).0
    }
}
