use std::fs;
use std::path::PathBuf;

use bevy_ecs::prelude::Component;
use vmux_job::CancelToken;

use crate::execution::Failure;
use crate::storage_runtime::jobs::Payload;

#[derive(Component, Clone)]
#[component(immutable)]
pub struct Rename {
    pub source: PathBuf,
    pub destination: PathBuf,
}

impl TryFrom<(Rename, CancelToken)> for Payload<()> {
    type Error = Failure;

    fn try_from((job, cancel): (Rename, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Layout reset canceled"));
        }
        fs::rename(job.source, job.destination)
            .map(Self)
            .map_err(|error| Failure::message(error.to_string()))
    }
}
