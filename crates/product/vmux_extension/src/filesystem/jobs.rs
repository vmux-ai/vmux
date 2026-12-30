use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, Operation, OperationBundle, OperationState};
use vmux_job::{
    JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskRunning, WorkerTaskSpawned,
};

use crate::core::{CleanupRequest, LoadRequest, Ticket, WriteTaskRequest};
use crate::snapshot::{ExtEntry, Index};

use super::{CleanupExecution, ExtensionMaintenance, FileStore, MaterializeRequest, WriteIndex};

pub(super) struct FilesystemJobsPlugin;

impl Plugin for FilesystemJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<ReadOutcome>::default(),
            WorkerTaskPlugin::<WriteOutcome>::default(),
            WorkerTaskPlugin::<CleanupOutcome>::default(),
            WorkerTaskPlugin::<MaterializeOutcome>::default(),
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

#[derive(Component)]
pub(super) struct Queued(pub(super) u64);

#[derive(Bundle)]
pub(super) struct QueuedBundle {
    cwd: Cwd,
    operation: OperationBundle,
    queued: Queued,
    lease: Lease,
}

impl From<(Ticket, PathBuf, u64)> for QueuedBundle {
    fn from((ticket, directory, order): (Ticket, PathBuf, u64)) -> Self {
        Self {
            cwd: Cwd(directory),
            operation: OperationBundle::named("extension.file"),
            queued: Queued(order),
            lease: Lease(ticket),
        }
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
    pub(super) directory: PathBuf,
    pub(super) request: LoadRequest,
}

#[derive(Component, Clone)]
pub(super) struct ReadOutcome(pub(super) Result<Index, String>);

#[derive(Component, Clone)]
pub(super) struct WriteJob {
    pub(super) directory: PathBuf,
    pub(super) request: WriteTaskRequest,
}

#[derive(Component, Clone)]
pub(super) struct WriteOutcome(pub(super) Result<(), String>);

#[derive(Component, Clone)]
pub(super) struct CleanupJob {
    pub(super) directory: PathBuf,
    pub(super) request: CleanupRequest,
}

#[derive(Component, Clone)]
pub(super) struct CleanupOutcome(pub(super) Result<(), String>);

#[derive(Component, Clone)]
pub(super) struct MaterializeJob {
    pub(super) directory: PathBuf,
    pub(super) request: MaterializeRequest,
}

#[derive(Component, Clone)]
pub(super) struct MaterializeOutcome(pub(super) Result<ExtEntry, String>);

fn submit_reads(
    pending: Populated<
        (Entity, &ReadJob, &OperationState),
        (
            With<Operation>,
            With<Executing>,
            With<PendingSubmission>,
            Without<WorkerTaskRunning<ReadOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let directory = job.directory.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| ReadOutcome(Index::try_from(FileStore(&directory))),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingSubmission>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_writes(
    pending: Populated<
        (Entity, &WriteJob, &OperationState),
        (
            With<Operation>,
            With<Executing>,
            With<PendingSubmission>,
            Without<WorkerTaskRunning<WriteOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let directory = job.directory.clone();
        let snapshot = job.request.snapshot.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| WriteOutcome(<()>::try_from(WriteIndex(FileStore(&directory), &snapshot))),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingSubmission>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_cleanups(
    pending: Populated<
        (Entity, &CleanupJob, &OperationState),
        (
            With<Operation>,
            With<Executing>,
            With<PendingSubmission>,
            Without<WorkerTaskRunning<CleanupOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let directory = job.directory.clone();
        let request = job.request.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| CleanupOutcome(<()>::try_from(CleanupExecution(&directory, &request))),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingSubmission>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_materializations(
    pending: Populated<
        (Entity, &MaterializeJob, &OperationState),
        (
            With<Operation>,
            With<Executing>,
            With<PendingSubmission>,
            Without<WorkerTaskRunning<MaterializeOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let directory = job.directory.clone();
        let request = job.request.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                MaterializeOutcome(ExtEntry::try_from((
                    ExtensionMaintenance(&directory),
                    &request,
                )))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingSubmission>()
                .try_insert(OperationState::Running);
        }
    }
}
