use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;

use bevy_ecs::prelude::Component;
use vmux_job::CancelToken;

use super::super::Payload;
use super::Location;

#[derive(Component, Clone)]
pub(crate) struct RemoveDirectory(pub Location);

impl TryFrom<(RemoveDirectory, CancelToken)> for Payload<()> {
    type Error = String;

    fn try_from((job, _cancel): (RemoveDirectory, CancelToken)) -> Result<Self, String> {
        let path = PathBuf::try_from(&job.0)?;
        match fs::remove_dir_all(path) {
            Ok(()) => Ok(Self(())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self(())),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[derive(Component, Clone)]
pub(crate) struct DirectoryProbe(pub Location);

impl TryFrom<(DirectoryProbe, CancelToken)> for Payload<Option<bool>> {
    type Error = String;

    fn try_from((job, _cancel): (DirectoryProbe, CancelToken)) -> Result<Self, String> {
        let path = PathBuf::try_from(&job.0)?;
        match path.symlink_metadata() {
            Ok(metadata) => Ok(Self(Some(metadata.is_dir()))),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self(None)),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[derive(Component, Clone)]
pub(crate) struct DirectoryFact(pub Option<bool>);

impl From<Option<bool>> for DirectoryFact {
    fn from(value: Option<bool>) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
pub(crate) struct Print(pub Vec<u8>);

impl TryFrom<(Print, CancelToken)> for Payload<()> {
    type Error = String;

    fn try_from((job, _cancel): (Print, CancelToken)) -> Result<Self, String> {
        io::stdout()
            .write_all(&job.0)
            .map_err(|error| error.to_string())?;
        Ok(Self(()))
    }
}
