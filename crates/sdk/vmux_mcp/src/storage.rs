use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;
use std::process::Command;

pub(crate) struct LocalFs<'a>(pub(crate) &'a Path);

impl TryFrom<LocalFs<'_>> for () {
    type Error = io::Error;

    fn try_from(target: LocalFs<'_>) -> Result<Self, Self::Error> {
        fs::create_dir_all(target.0)
    }
}

impl TryFrom<LocalFs<'_>> for File {
    type Error = io::Error;

    fn try_from(target: LocalFs<'_>) -> Result<Self, Self::Error> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target.0)
    }
}

pub(crate) struct LocalCommand(pub(crate) Command);

impl<S: AsRef<OsStr>> From<S> for LocalCommand {
    fn from(program: S) -> Self {
        Self(Command::new(program))
    }
}
