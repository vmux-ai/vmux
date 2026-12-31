use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::Path;
use std::process::Command;

pub(crate) struct CreateDirectory<'a>(pub(crate) &'a Path);

impl TryFrom<CreateDirectory<'_>> for () {
    type Error = io::Error;

    fn try_from(target: CreateDirectory<'_>) -> Result<Self, Self::Error> {
        fs::create_dir_all(target.0)
    }
}

pub(crate) struct NewFile<'a>(pub(crate) &'a Path);

impl TryFrom<NewFile<'_>> for File {
    type Error = io::Error;

    fn try_from(target: NewFile<'_>) -> Result<Self, Self::Error> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target.0)
    }
}

pub(crate) struct RemovedFile<'a>(pub(crate) &'a Path);

impl TryFrom<RemovedFile<'_>> for () {
    type Error = io::Error;

    fn try_from(target: RemovedFile<'_>) -> Result<Self, Self::Error> {
        fs::remove_file(target.0)
    }
}

pub(crate) struct SymlinkTarget<'a>(pub(crate) &'a Path);

impl TryFrom<SymlinkTarget<'_>> for Metadata {
    type Error = io::Error;

    fn try_from(target: SymlinkTarget<'_>) -> Result<Self, Self::Error> {
        fs::symlink_metadata(target.0)
    }
}

pub(crate) struct LocalCommand(pub(crate) Command);

impl<S: AsRef<OsStr>> From<S> for LocalCommand {
    fn from(program: S) -> Self {
        Self(Command::new(program))
    }
}
