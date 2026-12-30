use std::fs::Metadata;
use std::io::ErrorKind;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{BlockingRuntime, BlockingTaskPlugin, BlockingTaskSpawned, JobSet, Lane};
use vmux_path::{DirectoryEntries, DirectoryTreeCreated, LinkMetadata};

use crate::storage::CheckoutRegularFile;

use super::PendingIoFilter;

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

pub(super) struct FilesystemIoPlugin;

impl Plugin for FilesystemIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<CanonicalizeOutcome>::default(),
            BlockingTaskPlugin::<InspectOutcome>::default(),
            BlockingTaskPlugin::<CanonicalParentOutcome>::default(),
            BlockingTaskPlugin::<CreateDirectoryOutcome>::default(),
            BlockingTaskPlugin::<DirectoryPathsOutcome>::default(),
            BlockingTaskPlugin::<ReadFileOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_canonicalize,
                submit_inspect,
                submit_canonical_parent,
                submit_create_directory,
                submit_directory_paths,
                submit_read_file,
            )
                .in_set(JobSet::Submit),
        );
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Canonicalize(pub PathBuf);

#[derive(Component)]
pub struct CanonicalizeOutcome(pub Result<PathBuf, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Inspect(pub PathBuf);

#[derive(Component)]
pub struct InspectOutcome(pub Result<Option<Metadata>, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::worktree::checkout) struct CanonicalParent(pub PathBuf);

#[derive(Component)]
pub(in crate::worktree::checkout) struct CanonicalParentOutcome(pub Result<PathBuf, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::worktree::checkout) struct CreateDirectory(pub PathBuf);

#[derive(Component)]
pub(in crate::worktree::checkout) struct CreateDirectoryOutcome(pub Result<(), String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::worktree::checkout) struct DirectoryPaths(pub PathBuf);

#[derive(Component)]
pub(in crate::worktree::checkout) struct DirectoryPathsOutcome(
    pub Result<Option<Vec<PathBuf>>, String>,
);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::worktree::checkout) struct ReadFile {
    pub path: PathBuf,
    pub max_bytes: usize,
}

#[derive(Component)]
pub(in crate::worktree::checkout) struct ReadFileOutcome(pub Result<Vec<u8>, String>);

fn submit_canonicalize(
    pending: Query<(Entity, &Canonicalize, &OperationState), PendingIoFilter<CanonicalizeOutcome>>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| CanonicalizeOutcome(path.canonicalize().map_err(|error| error.to_string())),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Canonicalize>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_inspect(
    pending: Query<(Entity, &Inspect, &OperationState), PendingIoFilter<InspectOutcome>>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let outcome = match LinkMetadata::try_from(path.as_path()) {
                    Ok(metadata) => Ok(Some(metadata.0)),
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::NotFound | ErrorKind::NotADirectory
                        ) =>
                    {
                        Ok(None)
                    }
                    Err(error) => Err(error.to_string()),
                };
                InspectOutcome(outcome)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Inspect>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_canonical_parent(
    pending: Query<
        (Entity, &CanonicalParent, &OperationState),
        PendingIoFilter<CanonicalParentOutcome>,
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let result = (|| -> Result<PathBuf, String> {
                    let parent = path
                        .parent()
                        .ok_or_else(|| "worktree path has no parent".to_string())?;
                    let name = path
                        .file_name()
                        .ok_or_else(|| "worktree path has no file name".to_string())?;
                    let parent = parent.canonicalize().map_err(|error| error.to_string())?;
                    Ok(parent.join(name))
                })();
                CanonicalParentOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<CanonicalParent>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_create_directory(
    pending: Query<
        (Entity, &CreateDirectory, &OperationState),
        PendingIoFilter<CreateDirectoryOutcome>,
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                CreateDirectoryOutcome(
                    DirectoryTreeCreated::try_from(path.as_path())
                        .map(|_| ())
                        .map_err(|error| error.to_string()),
                )
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<CreateDirectory>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_directory_paths(
    pending: Query<
        (Entity, &DirectoryPaths, &OperationState),
        PendingIoFilter<DirectoryPathsOutcome>,
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let outcome = match DirectoryEntries::try_from(path.as_path()) {
                    Ok(entries) => {
                        let mut paths = Vec::new();
                        let mut failure = None;
                        for entry in entries.0 {
                            match entry {
                                Ok(entry) => paths.push(entry.path()),
                                Err(error) => {
                                    failure = Some(error.to_string());
                                    break;
                                }
                            }
                        }
                        match failure {
                            Some(error) => Err(error),
                            None => Ok(Some(paths)),
                        }
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::NotFound | ErrorKind::NotADirectory
                        ) =>
                    {
                        Ok(None)
                    }
                    Err(error) => Err(error.to_string()),
                };
                DirectoryPathsOutcome(outcome)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<DirectoryPaths>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_read_file(
    pending: Query<(Entity, &ReadFile, &OperationState), PendingIoFilter<ReadFileOutcome>>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.path.clone();
        let max_bytes = job.max_bytes;
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                ReadFileOutcome(
                    CheckoutRegularFile::try_from((path.as_path(), max_bytes)).map(|file| file.0),
                )
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<ReadFile>()
                .try_insert(OperationState::Running);
        }
    }
}
