use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::task::Waker;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands as WorldCommands, SystemParam};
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
            .add_systems(
                Update,
                (finish_reads, finish_aliases, finish_writes)
                    .chain()
                    .before(StoreSet::Load),
            )
            .add_systems(Update, start.in_set(FileSet));
    }
}

#[vmux_ecs::system_set]
pub(crate) struct FileSet;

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

pub struct FileStore;

impl FileStore {
    pub fn read(root: &Path) -> Result<Snapshot, Error> {
        let stored: StoredSnapshot =
            match ProjectStoreFile::try_from(root.join(".projects.ron").as_path()) {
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
                match ProjectStoreFile::try_from(root.join(".archive.ron").as_path()) {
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

    pub fn write(request: WriteTaskRequest, root: &Path) -> Result<BTreeSet<String>, Error> {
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
        vmux_path::AtomicFile::write(root.join(".projects.ron"), source.as_bytes())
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

type ActiveIo<'w, 's> =
    Query<'w, 's, &'static Cwd, Or<(With<ReadTask>, With<AliasTask>, With<WriteTask>)>>;

#[derive(SystemParam)]
struct FileOwners<'w, 's> {
    roots: Query<'w, 's, &'static Root>,
    writes: Query<'w, 's, &'static Writing>,
    states: Query<'w, 's, &'static OperationState>,
    rejected: MessageWriter<'w, WriteResult>,
}

impl FileOwners<'_, '_> {
    fn operation(&self, ticket: &Ticket) -> Option<Entity> {
        let root = self.roots.get(ticket.owner).ok()?;
        let writing = self.writes.get(ticket.owner).ok()?;
        if root.0 != ticket.directory || writing.ticket != *ticket {
            return None;
        }
        let state = self.states.get(writing.operation).ok()?;
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            return None;
        }
        Some(writing.operation)
    }

    fn start_read(request: &QueuedRead, directory: &Path, wake: Option<Waker>) -> ReadTask {
        let ticket = request.ticket.clone();
        let root = directory.to_path_buf();
        let task = IoTaskPool::get().spawn(async move {
            let result = FileStore::read(&root);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        ReadTask { ticket, task }
    }

    fn start_write(request: &QueuedWrite, directory: &Path, wake: Option<Waker>) -> WriteTask {
        let ticket = request.ticket.clone();
        let root = directory.to_path_buf();
        let payload = WriteTaskRequest {
            ticket: ticket.clone(),
            snapshot: request.snapshot.clone(),
        };
        let task = IoTaskPool::get().spawn(async move {
            let result = FileStore::write(payload, &root);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        WriteTask { ticket, task }
    }

    fn start_aliases(request: &QueuedAliases, root: &Path, wake: Option<Waker>) -> AliasTask {
        let ticket = request.ticket.clone();
        let root = root.to_path_buf();
        let directory = request.directory.clone();
        let task = IoTaskPool::get().spawn(async move {
            let resolved = vmux_path::PathIdentity::resolve(&directory);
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
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        AliasTask { ticket, task }
    }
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

fn start(
    reads: Query<(Entity, &Cwd, &QueuedRead)>,
    aliases: Query<(Entity, &Cwd, &QueuedAliases)>,
    writes: Query<(Entity, &Cwd, &QueuedWrite)>,
    active: ActiveIo,
    mut owners: FileOwners,
    wake: Option<Res<FileWake>>,
    mut commands: WorldCommands,
) {
    let mut occupied = HashSet::new();
    for directory in &active {
        occupied.insert(directory.0.clone());
    }
    for (entity, directory, request) in &reads {
        if !owners
            .roots
            .get(request.ticket.owner)
            .is_ok_and(|root| root.0 == request.ticket.directory)
        {
            commands.entity(entity).despawn();
            continue;
        }
        if !occupied.insert(directory.0.clone()) {
            continue;
        }
        let task = FileOwners::start_read(
            request,
            &directory.0,
            wake.as_deref().map(|wake| wake.0.clone()),
        );
        commands.entity(entity).remove::<QueuedRead>().insert(task);
    }
    for (entity, directory, request) in &writes {
        let Some(_) = owners.operation(&request.ticket) else {
            owners.rejected.write(WriteResult {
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
        };
        if !occupied.insert(directory.0.clone()) {
            continue;
        }
        let task = FileOwners::start_write(
            request,
            &directory.0,
            wake.as_deref().map(|wake| wake.0.clone()),
        );
        commands.entity(entity).remove::<QueuedWrite>().insert(task);
    }
    for (entity, directory, request) in &aliases {
        let Some(_) = owners.operation(&request.ticket) else {
            commands.entity(entity).despawn();
            continue;
        };
        if !occupied.insert(directory.0.clone()) {
            continue;
        }
        let task = FileOwners::start_aliases(
            request,
            &directory.0,
            wake.as_deref().map(|wake| wake.0.clone()),
        );
        commands
            .entity(entity)
            .remove::<QueuedAliases>()
            .insert(task);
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
