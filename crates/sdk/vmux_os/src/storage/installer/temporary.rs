use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use crossbeam_channel::{Receiver, Sender, bounded};
use tempfile::{Builder, TempDir};
use vmux_ecs::{JobWake, Operation, OperationAdmitted, OperationPolicy, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, CancelToken,
    JobSet, Lane,
};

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
    requests: Query<(Entity, &OperationState), (With<Operation>, With<In>)>,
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
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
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
        let sender = transfer.sender.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| {
                    if cancel.is_canceled() {
                        return Err("temporary directory creation canceled".into());
                    }
                    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
                    let directory = Builder::new()
                        .prefix("vmux-staging")
                        .tempdir_in(root)
                        .map_err(|error| error.to_string())?;
                    let _ = sender.try_send(TemporaryDirectory::from(directory));
                    Ok(())
                })();
                CreateTemporaryOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<CreateTemporary>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
pub struct TemporaryTransfer {
    pub sender: Sender<TemporaryDirectory>,
    pub receiver: Receiver<TemporaryDirectory>,
}

impl Default for TemporaryTransfer {
    fn default() -> Self {
        let (sender, receiver) = bounded(1);
        Self { sender, receiver }
    }
}

#[derive(Component, Clone)]
pub struct TemporaryDirectory {
    pub path: PathBuf,
    directory: Arc<Directory>,
}

impl From<TempDir> for TemporaryDirectory {
    fn from(directory: TempDir) -> Self {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemporaryExclusive(pub bool);

impl From<&TemporaryDirectory> for TemporaryExclusive {
    fn from(staging: &TemporaryDirectory) -> Self {
        Self(Arc::strong_count(&staging.directory) == 1)
    }
}

struct Directory {
    path: PathBuf,
    directory: Mutex<Option<TempDir>>,
}

struct TemporaryClosed(());

impl TryFrom<&Directory> for TemporaryClosed {
    type Error = String;

    fn try_from(directory: &Directory) -> Result<Self, Self::Error> {
        if let Some(temp) = directory
            .directory
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            temp.close().map_err(|error| error.to_string())?;
            return Ok(Self(()));
        }
        match fs::remove_dir_all(&directory.path) {
            Ok(()) => Ok(Self(())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self(())),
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
    pending: Query<
        (
            Entity,
            &CloseTemporary,
            &OperationState,
            Option<&OperationPolicy>,
            Has<OperationAdmitted>,
        ),
        (
            With<Operation>,
            Without<BlockingTaskRunning<CloseTemporaryOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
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
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                CloseTemporaryOutcome(
                    TemporaryClosed::try_from(staging.directory.as_ref()).map(|_| ()),
                )
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<CloseTemporary>()
                .try_insert(OperationState::Running);
        }
    }
}
