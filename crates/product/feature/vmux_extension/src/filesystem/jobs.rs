use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Cwd, Operation, OperationBundle, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};

use crate::core::{CleanupRequest, LoadRequest, Ticket, WriteTaskRequest};
use crate::snapshot::{ExtEntry, Index};

use super::{FileStore, MaterializeRequest};

pub(super) struct FilesystemJobsPlugin;

impl Plugin for FilesystemJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<ReadOutcome>::default(),
            BlockingTaskPlugin::<WriteOutcome>::default(),
            BlockingTaskPlugin::<CleanupOutcome>::default(),
            BlockingTaskPlugin::<MaterializeOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_reads.run_if(any_with_component::<PendingSubmission>),
                submit_writes.run_if(any_with_component::<PendingSubmission>),
                submit_cleanups.run_if(any_with_component::<PendingSubmission>),
                submit_materializations.run_if(any_with_component::<PendingSubmission>),
            )
                .in_set(JobSet::Submit),
        );
    }
}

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

#[derive(Component)]
pub(super) struct PendingSubmission;

#[derive(Component, Clone)]
pub(super) struct ReadJob {
    pub(super) directory: std::path::PathBuf,
    pub(super) request: LoadRequest,
}

#[derive(Component, Clone)]
pub(super) struct ReadOutcome(pub(super) Result<Index, String>);

#[derive(Component, Clone)]
pub(super) struct WriteJob {
    pub(super) directory: std::path::PathBuf,
    pub(super) request: WriteTaskRequest,
}

#[derive(Component, Clone)]
pub(super) struct WriteOutcome(pub(super) Result<(), String>);

#[derive(Component, Clone)]
pub(super) struct CleanupJob {
    pub(super) directory: std::path::PathBuf,
    pub(super) request: CleanupRequest,
}

#[derive(Component, Clone)]
pub(super) struct CleanupOutcome(pub(super) Result<(), String>);

#[derive(Component, Clone)]
pub(super) struct MaterializeJob {
    pub(super) directory: std::path::PathBuf,
    pub(super) request: MaterializeRequest,
}

#[derive(Component, Clone)]
pub(super) struct MaterializeOutcome(pub(super) Result<ExtEntry, String>);

type PendingReadQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static ReadJob, &'static OperationState),
    (
        With<Operation>,
        With<Executing>,
        With<PendingSubmission>,
        Without<BlockingTaskRunning<ReadOutcome>>,
    ),
>;

type PendingWriteQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static WriteJob, &'static OperationState),
    (
        With<Operation>,
        With<Executing>,
        With<PendingSubmission>,
        Without<BlockingTaskRunning<WriteOutcome>>,
    ),
>;

type PendingCleanupQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static CleanupJob, &'static OperationState),
    (
        With<Operation>,
        With<Executing>,
        With<PendingSubmission>,
        Without<BlockingTaskRunning<CleanupOutcome>>,
    ),
>;

type PendingMaterializeQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static MaterializeJob, &'static OperationState),
    (
        With<Operation>,
        With<Executing>,
        With<PendingSubmission>,
        Without<BlockingTaskRunning<MaterializeOutcome>>,
    ),
>;

fn submit_reads(pending: PendingReadQuery, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let directory = job.directory.clone();
        if submit.spawn(entity, Lane::Short, move || {
            ReadOutcome(FileStore::read(&directory))
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingSubmission>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_writes(pending: PendingWriteQuery, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let directory = job.directory.clone();
        let snapshot = job.request.snapshot.clone();
        if submit.spawn(entity, Lane::Short, move || {
            WriteOutcome(FileStore::write(&directory, &snapshot))
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingSubmission>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_cleanups(
    pending: PendingCleanupQuery,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let directory = job.directory.clone();
        let request = job.request.clone();
        if submit.spawn(entity, Lane::Short, move || {
            CleanupOutcome(FileStore::cleanup(&directory, &request))
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingSubmission>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_materializations(
    pending: PendingMaterializeQuery,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let directory = job.directory.clone();
        let request = job.request.clone();
        if submit.spawn(entity, Lane::Short, move || {
            MaterializeOutcome(FileStore::materialize(&directory, &request))
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingSubmission>()
                .try_insert(OperationState::Running);
        }
    }
}
