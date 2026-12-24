use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{JobWake, Operation, OperationAdmitted, OperationPolicy, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};

use super::{CleanupJobData, CleanupJobFilter, PendingJobData, PendingJobFilter};

#[derive(Resource)]
struct RegisteredTemporaryIo;

pub struct TemporaryIoPlugin;

impl Plugin for TemporaryIoPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<RegisteredTemporaryIo>() {
            return;
        }
        app.insert_resource(RegisteredTemporaryIo)
            .add_plugins((
                BlockingTaskPlugin::<CreateTemporaryOutcome>::default(),
                BlockingTaskPlugin::<CloseTemporaryOutcome>::default(),
            ))
            .add_systems(Update, (submit_create, submit_close).in_set(JobSet::Submit))
            .add_systems(
                PostUpdate,
                (
                    cleanup_request::<CreateTemporary>,
                    cleanup_request::<CloseTemporary>,
                )
                    .in_set(JobSet::Cleanup),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

fn cleanup_request<In: Component>(
    requests: Query<CleanupJobData, CleanupJobFilter<In>>,
    mut commands: Commands,
) {
    for (entity, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<In>();
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct CreateTemporary {
    pub root: PathBuf,
}

#[derive(Component)]
pub struct CreateTemporaryOutcome(pub Result<(), String>);

fn submit_create(
    pending: Query<
        (
            Entity,
            &CreateTemporary,
            &TemporaryTransfer,
            &OperationState,
            Option<&OperationPolicy>,
            Has<OperationAdmitted>,
        ),
        (
            With<Operation>,
            Without<BlockingTaskRunning<CreateTemporaryOutcome>>,
        ),
    >,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, transfer, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<CreateTemporary>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let root = job.root.clone();
        let transfer = transfer.clone();
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = (|| {
                if cancel.is_canceled() {
                    return Err("temporary directory creation canceled".into());
                }
                std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
                let directory = tempfile::Builder::new()
                    .prefix("vmux-staging")
                    .tempdir_in(root)
                    .map_err(|error| error.to_string())?;
                *transfer
                    .0
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                    Some(TemporaryDirectory::from(directory));
                Ok(())
            })();
            CreateTemporaryOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<CreateTemporary>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone, Default)]
pub struct TemporaryTransfer(pub Arc<Mutex<Option<TemporaryDirectory>>>);

#[derive(Component, Clone)]
pub struct TemporaryDirectory {
    pub path: PathBuf,
    directory: Arc<Directory>,
}

impl From<tempfile::TempDir> for TemporaryDirectory {
    fn from(directory: tempfile::TempDir) -> Self {
        let path = directory.path().to_path_buf();
        Self {
            path: path.clone(),
            directory: Arc::new(Directory {
                path,
                directory: Mutex::new(Some(directory)),
            }),
        }
    }
}

pub struct TemporaryDirectoryHandle<'a>(pub &'a TemporaryDirectory);

impl TemporaryDirectoryHandle<'_> {
    pub fn exclusive(&self) -> bool {
        Arc::strong_count(&self.0.directory) == 1
    }
}

struct Directory {
    path: PathBuf,
    directory: Mutex<Option<tempfile::TempDir>>,
}

impl Directory {
    fn close(&self) -> Result<(), String> {
        if let Some(directory) = self
            .directory
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            return directory.close().map_err(|error| error.to_string());
        }
        match std::fs::remove_dir_all(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct CloseTemporary {
    pub staging: TemporaryDirectory,
}

#[derive(Component)]
pub struct CloseTemporaryOutcome(pub Result<(), String>);

fn submit_close(
    pending: Query<PendingJobData<CloseTemporary>, PendingJobFilter<CloseTemporaryOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<CloseTemporary>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let staging = job.staging.clone();
        if submit.spawn(entity, Lane::Long, move || {
            CloseTemporaryOutcome(staging.directory.close())
        }) {
            commands
                .entity(entity)
                .try_remove::<CloseTemporary>()
                .try_insert(OperationState::Running);
        }
    }
}
