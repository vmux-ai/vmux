use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Cwd, OperationBundle};
use vmux_job::Job;

use crate::core::{CleanupRequest, LoadRequest, Ticket, WriteTaskRequest};
use crate::snapshot::{ExtEntry, Index};

use super::{FileStore, MaterializeRequest};

#[derive(Resource, Default)]
pub(super) struct Clock(pub(super) u64);

#[derive(SystemParam)]
pub(super) struct QueueClock<'w> {
    clock: ResMut<'w, Clock>,
}

impl QueueClock<'_> {
    pub(super) fn next(&mut self) -> u64 {
        self.clock.0 = self
            .clock
            .0
            .checked_add(1)
            .expect("extension IO order exhausted");
        self.clock.0
    }
}

#[derive(Component)]
pub(super) struct Queued(pub(super) u64);

impl Queued {
    pub(super) fn bundle(ticket: Ticket, directory: std::path::PathBuf, order: u64) -> impl Bundle {
        (
            Cwd(directory),
            OperationBundle::named("extension.file"),
            Self(order),
            Lease(ticket),
        )
    }
}

#[derive(Component)]
pub(super) struct Lease(pub(super) Ticket);

#[derive(Component)]
pub(super) struct Executing;

#[derive(EntityEvent)]
pub(super) struct Starting {
    pub(super) entity: Entity,
}

#[derive(Component, Clone)]
pub(super) struct ReadJob {
    pub(super) directory: std::path::PathBuf,
    pub(super) request: LoadRequest,
}

impl Job for ReadJob {
    type Output = Result<Index, String>;

    fn run(self) -> Self::Output {
        FileStore::read(&self.directory)
    }
}

#[derive(Component, Clone)]
pub(super) struct WriteJob {
    pub(super) directory: std::path::PathBuf,
    pub(super) request: WriteTaskRequest,
}

impl Job for WriteJob {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        FileStore::write(&self.directory, &self.request.snapshot)
    }
}

#[derive(Component, Clone)]
pub(super) struct CleanupJob {
    pub(super) directory: std::path::PathBuf,
    pub(super) request: CleanupRequest,
}

impl Job for CleanupJob {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        FileStore::cleanup(&self.directory, &self.request)
    }
}

#[derive(Component, Clone)]
pub(super) struct MaterializeJob {
    pub(super) directory: std::path::PathBuf,
    pub(super) request: MaterializeRequest,
}

impl Job for MaterializeJob {
    type Output = Result<ExtEntry, String>;

    fn run(self) -> Self::Output {
        FileStore::materialize(&self.directory, &self.request)
    }
}
