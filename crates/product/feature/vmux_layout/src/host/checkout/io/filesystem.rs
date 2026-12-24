use std::fs::{self, Metadata, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::PathBuf;

use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, JobSet, Lane};

use crate::platform::{Host, LayoutPlatform};

use super::{PendingIoData, PendingIoFilter};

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
pub(crate) struct Canonicalize(pub PathBuf);

#[derive(Component)]
pub(crate) struct CanonicalizeOutcome(pub Result<PathBuf, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(crate) struct Inspect(pub PathBuf);

#[derive(Component)]
pub(crate) struct InspectOutcome(pub Result<Option<Metadata>, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::host::checkout) struct CanonicalParent(pub PathBuf);

#[derive(Component)]
pub(in crate::host::checkout) struct CanonicalParentOutcome(pub Result<PathBuf, String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::host::checkout) struct CreateDirectory(pub PathBuf);

#[derive(Component)]
pub(in crate::host::checkout) struct CreateDirectoryOutcome(pub Result<(), String>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::host::checkout) struct DirectoryPaths(pub PathBuf);

#[derive(Component)]
pub(in crate::host::checkout) struct DirectoryPathsOutcome(
    pub Result<Option<Vec<PathBuf>>, String>,
);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::host::checkout) struct ReadFile {
    pub path: PathBuf,
    pub max_bytes: usize,
}

#[derive(Component)]
pub(in crate::host::checkout) struct ReadFileOutcome(pub Result<Vec<u8>, String>);

fn submit_canonicalize(
    pending: Query<PendingIoData<Canonicalize>, PendingIoFilter<CanonicalizeOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if submit.spawn(entity, Lane::Short, move || {
            CanonicalizeOutcome(path.canonicalize().map_err(|error| error.to_string()))
        }) {
            commands
                .entity(entity)
                .try_remove::<Canonicalize>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_inspect(
    pending: Query<PendingIoData<Inspect>, PendingIoFilter<InspectOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = match fs::symlink_metadata(path) {
                Ok(metadata) => Ok(Some(metadata)),
                Err(error)
                    if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
                {
                    Ok(None)
                }
                Err(error) => Err(error.to_string()),
            };
            InspectOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<Inspect>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_canonical_parent(
    pending: Query<PendingIoData<CanonicalParent>, PendingIoFilter<CanonicalParentOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if submit.spawn(entity, Lane::Short, move || {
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
        }) {
            commands
                .entity(entity)
                .try_remove::<CanonicalParent>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_create_directory(
    pending: Query<PendingIoData<CreateDirectory>, PendingIoFilter<CreateDirectoryOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if submit.spawn(entity, Lane::Short, move || {
            CreateDirectoryOutcome(fs::create_dir_all(path).map_err(|error| error.to_string()))
        }) {
            commands
                .entity(entity)
                .try_remove::<CreateDirectory>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_directory_paths(
    pending: Query<PendingIoData<DirectoryPaths>, PendingIoFilter<DirectoryPathsOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.0.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> Result<Option<Vec<PathBuf>>, String> {
                let entries = match fs::read_dir(path) {
                    Ok(entries) => entries,
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::NotFound | ErrorKind::NotADirectory
                        ) =>
                    {
                        return Ok(None);
                    }
                    Err(error) => return Err(error.to_string()),
                };
                let mut paths = Vec::new();
                for entry in entries {
                    paths.push(entry.map_err(|error| error.to_string())?.path());
                }
                Ok(Some(paths))
            })();
            DirectoryPathsOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<DirectoryPaths>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_read_file(
    pending: Query<PendingIoData<ReadFile>, PendingIoFilter<ReadFileOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = job.path.clone();
        let max_bytes = job.max_bytes;
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> Result<Vec<u8>, String> {
                let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
                if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                    return Err("checkout file must be a regular file".to_string());
                }
                let mut options = OpenOptions::new();
                options.read(true);
                Host::apply_regular_read_flags(&mut options);
                let file = options.open(&path).map_err(|error| error.to_string())?;
                let opened = file.metadata().map_err(|error| error.to_string())?;
                if !opened.file_type().is_file() {
                    return Err("checkout file must be a regular file".to_string());
                }
                let mut bytes = Vec::new();
                file.take(max_bytes.saturating_add(1) as u64)
                    .read_to_end(&mut bytes)
                    .map_err(|error| error.to_string())?;
                Ok(bytes)
            })();
            ReadFileOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<ReadFile>()
                .try_insert(OperationState::Running);
        }
    }
}
