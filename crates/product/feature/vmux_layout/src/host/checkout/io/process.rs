use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_git::GitError;
use vmux_git::worktree::{CheckoutInfo, WorktreeCommand};
use vmux_job::process::{BoundedOutput, BoundedProcess, BoundedProcessOptions, ProcessError};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, JobSet, Lane};

use crate::platform::{Host, LayoutPlatform};

use super::{PendingIoData, PendingIoFilter};

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

pub(super) struct ProcessIoPlugin;

impl Plugin for ProcessIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<ReferencesOutcome>::default(),
            BlockingTaskPlugin::<IdentifyOutcome>::default(),
            BlockingTaskPlugin::<RunCommandOutcome>::default(),
            BlockingTaskPlugin::<CreateOutcome>::default(),
            BlockingTaskPlugin::<AcquireOutcome>::default(),
            BlockingTaskPlugin::<WriteJournalOutcome>::default(),
            BlockingTaskPlugin::<RemoveJournalOutcome>::default(),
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
pub(in crate::host::checkout) struct References {
    pub directory: PathBuf,
    pub arguments: Vec<String>,
    pub guard: Arc<File>,
}

#[derive(Component)]
pub(in crate::host::checkout) struct ReferencesOutcome(pub Result<std::process::Output, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(crate) struct Identify(pub PathBuf);

#[derive(Component)]
pub(crate) struct IdentifyOutcome(pub Result<CheckoutInfo, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(crate) struct RunCommand(pub WorktreeCommand);

#[derive(Component)]
pub(crate) struct RunCommandOutcome(pub Result<(String, String, bool), GitError>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::host::checkout) struct Create {
    pub command: WorktreeCommand,
    pub destination: PathBuf,
}

pub(in crate::host::checkout) struct Created {
    pub command: Result<(String, String, bool), String>,
    pub directory: Result<(Arc<File>, Metadata), String>,
}

#[derive(Component)]
pub(in crate::host::checkout) struct CreateOutcome(pub Created);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::host::checkout) struct Acquire(pub PathBuf);

#[derive(Component)]
pub(in crate::host::checkout) struct AcquireOutcome(pub Result<Option<Arc<File>>, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::host::checkout) struct WriteJournal {
    pub path: PathBuf,
    pub staging: PathBuf,
    pub bytes: Vec<u8>,
    pub guard: Option<Arc<File>>,
}

#[derive(Component)]
pub(in crate::host::checkout) struct WriteJournalOutcome(pub Result<(), String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::host::checkout) struct RemoveJournal(pub PathBuf);

#[derive(Component)]
pub(in crate::host::checkout) struct RemoveJournalOutcome(pub Result<(), String>);

fn submit_references(
    pending: Query<PendingIoData<References>, PendingIoFilter<ReferencesOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Process, move |cancel| {
            let mut command = std::process::Command::new("lsof");
            command.current_dir(&job.directory).args(&job.arguments);
            let options = BoundedProcessOptions::new(Duration::from_secs(5), 2 * 1024 * 1024)
                .with_grace(Duration::ZERO);
            let output = BoundedProcess::run(command, options, cancel.checker())
                .map(BoundedOutput::into_std_output)
                .map_err(|error| match error {
                    ProcessError::OutputLimitExceeded(_) => {
                        "native reference output exceeded its limit".to_string()
                    }
                    ProcessError::TimedOut => "native reference inspection timed out".to_string(),
                    other => other.to_string(),
                });
            drop(job.guard);
            ReferencesOutcome(output)
        }) {
            commands
                .entity(entity)
                .try_remove::<References>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_identify(
    pending: Query<PendingIoData<Identify>, PendingIoFilter<IdentifyOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if submit.spawn(entity, Lane::Process, move || {
            IdentifyOutcome(CheckoutInfo::try_from(path.as_path()).map_err(|error| error.0))
        }) {
            commands
                .entity(entity)
                .try_remove::<Identify>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_run_command(
    pending: Query<PendingIoData<RunCommand>, PendingIoFilter<RunCommandOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let command = job.0.clone();
        if submit.spawn(entity, Lane::Process, move || {
            RunCommandOutcome(command.run())
        }) {
            commands
                .entity(entity)
                .try_remove::<RunCommand>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_create(
    pending: Query<PendingIoData<Create>, PendingIoFilter<CreateOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Process, move || {
            let guard = job.command.guard.clone();
            let command = job.command.run().map_err(|error| error.0);
            let directory = OpenOptions::new()
                .read(true)
                .open(job.destination)
                .and_then(|file| file.metadata().map(|metadata| (Arc::new(file), metadata)))
                .map_err(|error| error.to_string());
            drop(guard);
            CreateOutcome(Created { command, directory })
        }) {
            commands
                .entity(entity)
                .try_remove::<Create>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_acquire(
    pending: Query<PendingIoData<Acquire>, PendingIoFilter<AcquireOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> Result<Option<Arc<File>>, String> {
                let file = OpenOptions::new()
                    .create(true)
                    .read(true)
                    .write(true)
                    .truncate(false)
                    .open(path.join("vmux-worktrees.lock"))
                    .map_err(|error| error.to_string())?;
                if Host::try_lock_exclusive(&file).map_err(|error| error.to_string())? {
                    Ok(Some(Arc::new(file)))
                } else {
                    Ok(None)
                }
            })();
            AcquireOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<Acquire>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_write_journal(
    pending: Query<PendingIoData<WriteJournal>, PendingIoFilter<WriteJournalOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> Result<(), String> {
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&job.staging)
                    .map_err(|error| error.to_string())?;
                let result = match file.write_all(&job.bytes) {
                    Ok(()) => file.sync_all(),
                    Err(error) => Err(error),
                };
                drop(file);
                if let Err(error) = result {
                    let _ = fs::remove_file(&job.staging);
                    return Err(error.to_string());
                }
                if let Err(error) = fs::rename(&job.staging, &job.path) {
                    let _ = fs::remove_file(&job.staging);
                    return Err(error.to_string());
                }
                let directory = job
                    .path
                    .parent()
                    .ok_or_else(|| "journal has no parent directory".to_string())?;
                OpenOptions::new()
                    .read(true)
                    .open(directory)
                    .and_then(|directory| directory.sync_all())
                    .map_err(|error| error.to_string())?;
                drop(job.guard);
                Ok(())
            })();
            WriteJournalOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<WriteJournal>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_remove_journal(
    pending: Query<PendingIoData<RemoveJournal>, PendingIoFilter<RemoveJournalOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = match fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
            };
            RemoveJournalOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<RemoveJournal>()
                .try_insert(OperationState::Running);
        }
    }
}
