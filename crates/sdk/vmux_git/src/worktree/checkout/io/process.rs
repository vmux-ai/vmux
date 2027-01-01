use std::fs::{File, Metadata};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::Duration;

use crate::GitError;
use crate::core::repository::CommandText;
use crate::storage::{CheckoutRegularFile, CheckoutStorage};
use crate::worktree::{CheckoutInfo, WorktreeCommand};
use bevy_app::prelude::*;
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::process::{BoundedProcess, BoundedProcessOptions, ProcessError};
use vmux_job::{CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskSpawned};

use super::PendingIoFilter;

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

pub(super) struct ProcessIoPlugin;

impl Plugin for ProcessIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<ReferencesOutcome>::default(),
            WorkerTaskPlugin::<IdentifyOutcome>::default(),
            WorkerTaskPlugin::<RunCommandOutcome>::default(),
            WorkerTaskPlugin::<CreateOutcome>::default(),
            WorkerTaskPlugin::<AcquireOutcome>::default(),
            WorkerTaskPlugin::<WriteJournalOutcome>::default(),
            WorkerTaskPlugin::<RemoveJournalOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_references,
                submit_identify,
                submit_run_command,
                submit_create,
                submit_acquire,
                submit_write_journal,
                submit_remove_journal,
            )
                .in_set(JobSet::Submit),
        );
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::worktree::checkout) struct References {
    pub directory: PathBuf,
    pub arguments: Vec<String>,
    pub guard: Arc<File>,
}

#[derive(Component)]
pub(in crate::worktree::checkout) struct ReferencesOutcome(pub Result<Output, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Identify(pub PathBuf);

#[derive(Component)]
pub struct IdentifyOutcome(pub Result<CheckoutInfo, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct RunCommand(pub WorktreeCommand);

#[derive(Component)]
pub struct RunCommandOutcome(pub Result<(String, String, bool), GitError>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::worktree::checkout) struct Create {
    pub command: WorktreeCommand,
    pub destination: PathBuf,
}

pub(in crate::worktree::checkout) struct Created {
    pub command: Result<(String, String, bool), String>,
    pub directory: Result<(Arc<File>, Metadata), String>,
}

#[derive(Component)]
pub(in crate::worktree::checkout) struct CreateOutcome(pub Created);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::worktree::checkout) struct Acquire(pub PathBuf);

#[derive(Component)]
pub(in crate::worktree::checkout) struct AcquireOutcome(pub Result<Option<Arc<File>>, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::worktree::checkout) struct WriteJournal {
    pub path: PathBuf,
    pub staging: PathBuf,
    pub bytes: Vec<u8>,
    pub guard: Option<Arc<File>>,
}

#[derive(Component)]
pub(in crate::worktree::checkout) struct WriteJournalOutcome(pub Result<(), String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::worktree::checkout) struct RemoveJournal(pub PathBuf);

#[derive(Component)]
pub(in crate::worktree::checkout) struct RemoveJournalOutcome(pub Result<(), String>);

fn submit_references(
    pending: Query<(Entity, &References, &OperationState), PendingIoFilter<ReferencesOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |cancel: CancelToken| {
                let mut command = Command::from(CheckoutStorage(job.directory));
                command.args(&job.arguments);
                let options = BoundedProcessOptions {
                    grace: Duration::ZERO,
                    ..BoundedProcessOptions::from((Duration::from_secs(5), 2 * 1024 * 1024))
                };
                let cancel_check = cancel.clone();
                let output =
                    BoundedProcess::try_from((command, options, move || bool::from(&cancel_check)))
                        .map(|process| Output::from(process.0))
                        .map_err(|error| match error {
                            ProcessError::OutputLimitExceeded(_) => {
                                "native reference output exceeded its limit".to_string()
                            }
                            ProcessError::TimedOut => {
                                "native reference inspection timed out".to_string()
                            }
                            other => other.to_string(),
                        });
                drop(job.guard);
                ReferencesOutcome(output)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<References>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_identify(
    pending: Query<(Entity, &Identify, &OperationState), PendingIoFilter<IdentifyOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| {
                IdentifyOutcome(CheckoutInfo::try_from(path.as_path()).map_err(|error| error.0))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Identify>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_run_command(
    pending: Query<(Entity, &RunCommand, &OperationState), PendingIoFilter<RunCommandOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let command = job.0.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| RunCommandOutcome(CommandText::try_from(command).map(|text| text.0)),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<RunCommand>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_create(
    pending: Query<(Entity, &Create, &OperationState), PendingIoFilter<CreateOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| {
                let guard = job.command.guard.clone();
                let command = CommandText::try_from(job.command)
                    .map(|text| text.0)
                    .map_err(|error| error.0);
                let directory = <(Arc<File>, Metadata)>::try_from(CheckoutStorage(job.destination));
                drop(guard);
                CreateOutcome(Created { command, directory })
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Create>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_acquire(
    pending: Query<(Entity, &Acquire, &OperationState), PendingIoFilter<AcquireOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| AcquireOutcome(Option::<Arc<File>>::try_from(CheckoutStorage(path))),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Acquire>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_write_journal(
    pending: Query<(Entity, &WriteJournal, &OperationState), PendingIoFilter<WriteJournalOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let result = CheckoutRegularFile::try_from((
                    job.path.as_path(),
                    job.staging.as_path(),
                    job.bytes.as_slice(),
                ))
                .map(|_| ());
                drop(job.guard);
                WriteJournalOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<WriteJournal>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_remove_journal(
    pending: Query<
        (Entity, &RemoveJournal, &OperationState),
        PendingIoFilter<RemoveJournalOutcome>,
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| RemoveJournalOutcome(<()>::try_from(CheckoutStorage(path))),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<RemoveJournal>()
                .try_insert(OperationState::Running);
        }
    }
}
