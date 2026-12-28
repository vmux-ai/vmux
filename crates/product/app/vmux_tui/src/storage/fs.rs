use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use std::process::Command;

use crate::platform::PreviewOpenPrepared;

pub(crate) struct PreviewFile(pub(crate) Option<File>);

impl TryFrom<&Path> for PreviewFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        if !PreviewOpenPrepared::from((path, &mut options)).0 {
            return Ok(Self(None));
        }
        options.open(path).map(|file| Self(Some(file)))
    }
}

pub(crate) struct DockerCommand(pub(crate) Command);

impl From<&[&str]> for DockerCommand {
    fn from(args: &[&str]) -> Self {
        let mut command = Command::new("docker");
        command.args(args);
        Self(command)
    }
}
