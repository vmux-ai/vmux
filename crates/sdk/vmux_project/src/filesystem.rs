use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::task::Waker;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_ecs::system::Commands as WorldCommands;
use bevy_tasks::{IoTaskPool, Task, TaskPool};
use serde::{Deserialize, Serialize};
use vmux_ecs::{Cwd, OperationState};

use crate::platform::{ImportedAliases, ProjectPlatformPlugin, ProjectStoreFile};
use crate::registration::Writing;

use crate::{
    AliasCompleted, AliasRequest, Error, LoadCompleted, Record, Root, Snapshot, StoreSet, Ticket,
    WriteResult, WriteTaskRequest,
};

pub struct FilesystemPlugin;

impl Plugin for FilesystemPlugin {
    fn build(&self, app: &mut App) {
        IoTaskPool::get_or_init(TaskPool::new);
        app.add_plugins(ProjectPlatformPlugin)
            .add_message::<AliasRequest>()
            .add_message::<AliasCompleted>()
            .configure_sets(Update, FileSet.after(StoreSet::Write))
            .configure_sets(
                Update,
                (
                    FileStartPhase::Reads,
                    FileStartPhase::Writes,
                    FileStartPhase::Aliases,
                )
                    .chain()
                    .in_set(FileSet),
            )
            .add_systems(
                Update,
                (finish_reads, finish_aliases, finish_writes)
                    .chain()
                    .before(StoreSet::Load),
            )
            .add_systems(
                Update,
                (
                    (start_reads, ApplyDeferred)
                        .chain()
                        .in_set(FileStartPhase::Reads),
                    (start_writes, ApplyDeferred)
                        .chain()
                        .in_set(FileStartPhase::Writes),
                    start_aliases.in_set(FileStartPhase::Aliases),
                ),
            );
    }
}

#[vmux_ecs::system_set]
pub(crate) struct FileSet;

#[vmux_ecs::system_set]
enum FileStartPhase {
    Reads,
    Writes,
    Aliases,
}

#[derive(Resource, Clone)]
pub struct FileWake(pub Waker);

#[derive(Component)]
pub(crate) struct QueuedRead {
    pub(crate) ticket: Ticket,
}

#[derive(Component)]
pub(crate) struct QueuedWrite {
    pub(crate) ticket: Ticket,
    pub(crate) snapshot: Snapshot,
}

#[derive(Component)]
pub(crate) struct QueuedAliases {
    pub(crate) ticket: Ticket,
    pub(crate) directory: PathBuf,
}

#[derive(Component)]
struct ReadTask {
    ticket: Ticket,
    task: Task<Result<Snapshot, Error>>,
}

#[derive(Component)]
struct WriteTask {
    ticket: Ticket,
    task: Task<Result<BTreeSet<String>, Error>>,
}

#[derive(Component)]
struct AliasTask {
    ticket: Ticket,
    task: Task<Result<Vec<PathBuf>, Error>>,
}

pub struct FileStore<'a>(pub &'a Path);

impl FileStore<'_> {
    pub fn read(&self) -> Result<Snapshot, Error> {
        let stored: StoredSnapshot =
            match ProjectStoreFile::try_from(self.0.join(".projects.ron").as_path()) {
                Ok(source) => ron::from_str(&source.0)
                    .map_err(|error| Error::Unavailable(error.to_string()))?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    StoredSnapshot::default()
                }
                Err(error) => return Err(Error::Unavailable(error.to_string())),
            };
        if stored.version > 1 {
            return Err(Error::Unavailable(
                "unsupported project store version".to_string(),
            ));
        }
        let mut snapshot = Snapshot {
            projects: stored.projects,
            hidden: stored.hidden,
            archived: stored.archived,
        };
        if stored.version == 0 {
            let archive: LegacyArchive =
                match ProjectStoreFile::try_from(self.0.join(".archive.ron").as_path()) {
                    Ok(source) => ron::from_str(&source.0)
                        .map_err(|error| Error::Unavailable(error.to_string()))?,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        LegacyArchive::default()
                    }
                    Err(error) => return Err(Error::Unavailable(error.to_string())),
                };
            snapshot.archived.extend(archive.projects);
        }
        Ok(snapshot)
    }

    pub fn write(&self, request: WriteTaskRequest) -> Result<BTreeSet<String>, Error> {
        let snapshot = request.snapshot;
        let hidden = snapshot.hidden.clone();
        let stored = StoredSnapshot {
            projects: snapshot.projects,
            hidden: snapshot.hidden,
            archived: snapshot.archived,
            version: 1,
        };
        let source =
            ron::ser::to_string(&stored).map_err(|error| Error::Unavailable(error.to_string()))?;
        vmux_path::AtomicFile::write(self.0.join(".projects.ron"), source.as_bytes())
            .map_err(|error| Error::Unavailable(error.to_string()))?;
        Ok(hidden)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct StoredSnapshot {
    #[serde(default)]
    projects: BTreeMap<String, Record>,
    #[serde(default)]
    hidden: BTreeSet<String>,
    #[serde(default)]
    archived: BTreeSet<String>,
    #[serde(default)]
    version: u8,
}

#[derive(Default, Deserialize)]
struct LegacyArchive {
    projects: BTreeSet<String>,
}

struct FileWakePoller<'a>(Option<&'a FileWake>);

impl FileWakePoller<'_> {
    fn poll_waker<T>(waker: &Waker, task: &mut Task<T>) -> Option<T> {
        let mut context = std::task::Context::from_waker(waker);
        match std::future::Future::poll(std::pin::Pin::new(task), &mut context) {
            std::task::Poll::Ready(value) => Some(value),
            std::task::Poll::Pending => None,
        }
    }

    #[cfg(test)]
    fn poll_with<T>(wake: &FileWake, task: &mut Task<T>) -> Option<T> {
        Self::poll_waker(&wake.0, task)
    }

    fn poll<T>(&self, task: &mut Task<T>) -> Option<T> {
        let waker = self.0.map_or(Waker::noop(), |wake| &wake.0);
        Self::poll_waker(waker, task)
    }
}

fn start_reads(
    reads: Query<(Entity, &Cwd, &QueuedRead)>,
    active: Query<&Cwd, Or<(With<ReadTask>, With<AliasTask>, With<WriteTask>)>>,
    roots: Query<&Root>,
    wake: Option<Res<FileWake>>,
    mut commands: WorldCommands,
) {
    let mut occupied = HashSet::new();
    for directory in &active {
        occupied.insert(directory.0.clone());
    }
    for (entity, directory, request) in &reads {
        if !roots
            .get(request.ticket.owner)
            .is_ok_and(|root| root.0 == request.ticket.directory)
        {
            commands.entity(entity).despawn();
            continue;
        }
        if !occupied.insert(directory.0.clone()) {
            continue;
        }
        let ticket = request.ticket.clone();
        let root = directory.0.clone();
        let waker = wake.as_deref().map(|wake| wake.0.clone());
        let task = IoTaskPool::get().spawn(async move {
            let result = FileStore(&root).read();
            if let Some(wake) = waker {
                wake.wake();
            }
            result
        });
        commands
            .entity(entity)
            .remove::<QueuedRead>()
            .insert(ReadTask { ticket, task });
    }
}

fn start_writes(
    writes: Query<(Entity, &Cwd, &QueuedWrite)>,
    active: Query<&Cwd, Or<(With<ReadTask>, With<AliasTask>, With<WriteTask>)>>,
    owners: Query<(&Root, &Writing)>,
    states: Query<&OperationState>,
    mut rejected: MessageWriter<WriteResult>,
    wake: Option<Res<FileWake>>,
    mut commands: WorldCommands,
) {
    let mut occupied = HashSet::new();
    for directory in &active {
        occupied.insert(directory.0.clone());
    }
    for (entity, directory, request) in &writes {
        let valid = owners
            .get(request.ticket.owner)
            .ok()
            .filter(|(root, writing)| {
                root.0 == request.ticket.directory && writing.ticket == request.ticket
            })
            .and_then(|(_, writing)| states.get(writing.operation).ok())
            .is_some_and(|state| {
                matches!(state, OperationState::Pending | OperationState::Running)
            });
        if !valid {
            rejected.write(WriteResult {
                ticket: request.ticket.clone(),
                result: Err(Error::Unavailable(
                    "project write canceled before IO".into(),
                )),
            });
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            commands.entity(entity).despawn();
            continue;
        }
        if !occupied.insert(directory.0.clone()) {
            continue;
        }
        let ticket = request.ticket.clone();
        let root = directory.0.clone();
        let payload = WriteTaskRequest {
            ticket: ticket.clone(),
            snapshot: request.snapshot.clone(),
        };
        let waker = wake.as_deref().map(|wake| wake.0.clone());
        let task = IoTaskPool::get().spawn(async move {
            let result = FileStore(&root).write(payload);
            if let Some(wake) = waker {
                wake.wake();
            }
            result
        });
        commands
            .entity(entity)
            .remove::<QueuedWrite>()
            .insert(WriteTask { ticket, task });
    }
}

fn start_aliases(
    aliases: Query<(Entity, &Cwd, &QueuedAliases)>,
    active: Query<&Cwd, Or<(With<ReadTask>, With<AliasTask>, With<WriteTask>)>>,
    owners: Query<(&Root, &Writing)>,
    states: Query<&OperationState>,
    wake: Option<Res<FileWake>>,
    mut commands: WorldCommands,
) {
    let mut occupied = HashSet::new();
    for directory in &active {
        occupied.insert(directory.0.clone());
    }
    for (entity, directory, request) in &aliases {
        let valid = owners
            .get(request.ticket.owner)
            .ok()
            .filter(|(root, writing)| {
                root.0 == request.ticket.directory && writing.ticket == request.ticket
            })
            .and_then(|(_, writing)| states.get(writing.operation).ok())
            .is_some_and(|state| {
                matches!(state, OperationState::Pending | OperationState::Running)
            });
        if !valid {
            commands.entity(entity).despawn();
            continue;
        }
        if !occupied.insert(directory.0.clone()) {
            continue;
        }
        let ticket = request.ticket.clone();
        let root = directory.0.clone();
        let target_dir = request.directory.clone();
        let waker = wake.as_deref().map(|wake| wake.0.clone());
        let task = IoTaskPool::get().spawn(async move {
            let resolved = vmux_path::PathIdentity::resolve(&target_dir);
            let mut paths = Vec::new();
            if let Ok(relative) = resolved.as_path().strip_prefix(&root) {
                paths.push(relative.to_path_buf());
            }
            let imports = root.join("imported");
            let result = ImportedAliases::try_from((root.as_path(), imports.as_path(), &resolved))
                .map(|imported| {
                    paths.extend(imported.0);
                    paths
                });
            if let Some(wake) = waker {
                wake.wake();
            }
            result
        });
        commands
            .entity(entity)
            .remove::<QueuedAliases>()
            .insert(AliasTask { ticket, task });
    }
}

fn finish_reads(
    mut tasks: Query<(Entity, &mut ReadTask)>,
    mut results: MessageWriter<LoadCompleted>,
    wake: Option<Res<FileWake>>,
    mut commands: WorldCommands,
) {
    let poller = FileWakePoller(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        let Some(result) = poller.poll(&mut task.task) else {
            continue;
        };
        results.write(LoadCompleted {
            ticket: task.ticket.clone(),
            result,
        });
        commands.entity(entity).despawn();
    }
}

fn finish_writes(
    mut tasks: Query<(Entity, &mut WriteTask)>,
    mut results: MessageWriter<WriteResult>,
    wake: Option<Res<FileWake>>,
    mut commands: WorldCommands,
) {
    let poller = FileWakePoller(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        let Some(result) = poller.poll(&mut task.task) else {
            continue;
        };
        results.write(WriteResult {
            ticket: task.ticket.clone(),
            result,
        });
        commands.entity(entity).despawn();
    }
}

fn finish_aliases(
    mut tasks: Query<(Entity, &mut AliasTask)>,
    mut results: MessageWriter<AliasCompleted>,
    wake: Option<Res<FileWake>>,
    mut commands: WorldCommands,
) {
    let poller = FileWakePoller(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        let Some(result) = poller.poll(&mut task.task) else {
            continue;
        };
        results.write(AliasCompleted {
            ticket: task.ticket.clone(),
            result,
        });
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests;
