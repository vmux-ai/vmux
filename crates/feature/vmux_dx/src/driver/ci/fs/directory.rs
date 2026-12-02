use std::io::Write;

use bevy_ecs::prelude::Component;
use vmux_job::Job;

use super::{Location, Written};
use crate::ci::io::IoJob;

#[derive(Clone)]
pub(crate) struct RemoveDirectory(pub Location);

impl IoJob for RemoveDirectory {
    type Data = Written;
}

impl Job for RemoveDirectory {
    type Output = Result<Written, String>;

    fn run(self) -> Self::Output {
        let path = self.0.resolve()?;
        match std::fs::remove_dir_all(path) {
            Ok(()) => Ok(Written),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Written),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[derive(Clone)]
pub(crate) struct DirectoryProbe(pub Location);

impl IoJob for DirectoryProbe {
    type Data = DirectoryFact;
}

impl Job for DirectoryProbe {
    type Output = Result<DirectoryFact, String>;

    fn run(self) -> Self::Output {
        let path = self.0.resolve()?;
        match path.symlink_metadata() {
            Ok(metadata) => Ok(DirectoryFact(Some(metadata.is_dir()))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(DirectoryFact(None)),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[derive(Component, Clone)]
pub(crate) struct DirectoryFact(pub Option<bool>);

#[derive(Clone)]
pub(crate) struct Print(pub Vec<u8>);

impl IoJob for Print {
    type Data = Written;
}

impl Job for Print {
    type Output = Result<Written, String>;

    fn run(self) -> Self::Output {
        std::io::stdout()
            .write_all(&self.0)
            .map_err(|error| error.to_string())?;
        Ok(Written)
    }
}
