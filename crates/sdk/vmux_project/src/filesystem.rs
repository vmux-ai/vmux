use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::task::Waker;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands as WorldCommands, SystemParam};
use bevy_tasks::{IoTaskPool, Task, TaskPool, futures_lite::future};
use serde::{Deserialize, Serialize};
use vmux_ecs::{Cwd, OperationState};

use crate::registration::Writing;

use crate::{
    AliasCompleted, AliasRequest, Error, LoadCompleted, LoadRequest, Record, Root, Snapshot,
    StoreSet, Ticket, WriteResult, WriteTaskRequest,
};

pub struct FilesystemPlugin;

impl Plugin for FilesystemPlugin {
    fn build(&self, app: &mut App) {
        IoTaskPool::get_or_init(TaskPool::new);
        app.add_message::<AliasRequest>()
            .add_message::<AliasCompleted>()
            .configure_sets(Update, FileSet.after(StoreSet::Write))
            .add_systems(Update, read.after(StoreSet::Load).before(FileSet))
            .add_systems(Update, write.after(StoreSet::Write).before(FileSet))
            .add_systems(Update, aliases.after(StoreSet::Write).before(FileSet))
            .add_systems(
                Update,
                (finish_reads, finish_aliases, finish_writes)
                    .chain()
                    .before(StoreSet::Load),
            )
            .add_systems(Update, start.in_set(FileSet));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct FileSet;

#[derive(Resource, Clone)]
pub struct FileWake(pub Waker);

impl FileWake {
    fn poll<T>(&self, task: &mut Task<T>) -> Option<T> {
        let mut context = std::task::Context::from_waker(&self.0);
        match std::future::Future::poll(std::pin::Pin::new(task), &mut context) {
            std::task::Poll::Ready(value) => Some(value),
            std::task::Poll::Pending => None,
        }
    }
}

#[derive(Component)]
struct QueuedRead {
    ticket: Ticket,
}

impl QueuedRead {
    fn start(&self, directory: &Path, wake: Option<Waker>) -> ReadTask {
        let ticket = self.ticket.clone();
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
}

#[derive(Component)]
struct QueuedWrite {
    ticket: Ticket,
    snapshot: Snapshot,
}

impl QueuedWrite {
    fn start(&self, directory: &Path, wake: Option<Waker>) -> WriteTask {
        let ticket = self.ticket.clone();
        let root = directory.to_path_buf();
        let request = WriteTaskRequest {
            ticket: ticket.clone(),
            snapshot: self.snapshot.clone(),
        };
        let task = IoTaskPool::get().spawn(async move {
            let result = FileStore::write(request, &root);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        WriteTask { ticket, task }
    }
}

#[derive(Component)]
struct QueuedAliases {
    ticket: Ticket,
    directory: PathBuf,
}

impl QueuedAliases {
    fn start(&self, root: &Path, wake: Option<Waker>) -> AliasTask {
        let ticket = self.ticket.clone();
        let root = root.to_path_buf();
        let directory = self.directory.clone();
        let task = IoTaskPool::get().spawn(async move {
            let result = FileStore::aliases(&root, &directory);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        AliasTask { ticket, task }
    }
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
            match crate::driver::FilesystemIo::read_to_string(&root.join(".projects.ron")) {
                Ok(source) => {
                    ron::from_str(&source).map_err(|error| Error::Unavailable(error.to_string()))?
                }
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
                match crate::driver::FilesystemIo::read_to_string(&root.join(".archive.ron")) {
                    Ok(source) => ron::from_str(&source)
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

    fn aliases(root: &Path, directory: &Path) -> Result<Vec<PathBuf>, Error> {
        let directory = vmux_path::PathIdentity::resolve(directory);
        let mut paths = Vec::new();
        if let Ok(relative) = directory.as_path().strip_prefix(root) {
            paths.push(relative.to_path_buf());
        }
        let imports = root.join("imported");
        paths.extend(crate::driver::FilesystemIo::imported_aliases(
            root, &imports, &directory,
        )?);
        Ok(paths)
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

fn read(
    mut requests: MessageReader<LoadRequest>,
    roots: Query<(Entity, &Root)>,
    mut completed: MessageWriter<LoadCompleted>,
    mut commands: WorldCommands,
) {
    for request in requests.read() {
        if !roots
            .get(request.ticket.owner)
            .is_ok_and(|(_, root)| root.0 == request.ticket.directory)
        {
            continue;
        }
        let directory = vmux_path::PathIdentity::resolve(&request.ticket.directory).into_path_buf();
        if roots.iter().any(|(owner, root)| {
            owner != request.ticket.owner
                && vmux_path::PathIdentity::resolve(&root.0).as_path() == directory
        }) {
            completed.write(LoadCompleted {
                ticket: request.ticket.clone(),
                result: Err(Error::Duplicate),
            });
            continue;
        }
        commands.spawn((
            Cwd(directory),
            QueuedRead {
                ticket: request.ticket.clone(),
            },
        ));
    }
}

fn write(
    mut requests: MessageReader<WriteTaskRequest>,
    roots: Query<&Root>,
    mut commands: WorldCommands,
) {
    for request in requests.read() {
        if !roots
            .get(request.ticket.owner)
            .is_ok_and(|root| root.0 == request.ticket.directory)
        {
            continue;
        }
        let directory = vmux_path::PathIdentity::resolve(&request.ticket.directory).into_path_buf();
        commands.spawn((
            Cwd(directory),
            QueuedWrite {
                ticket: request.ticket.clone(),
                snapshot: request.snapshot.clone(),
            },
        ));
    }
}

fn aliases(
    mut requests: MessageReader<AliasRequest>,
    roots: Query<&Root>,
    mut commands: WorldCommands,
) {
    for request in requests.read() {
        if !roots
            .get(request.ticket.owner)
            .is_ok_and(|root| root.0 == request.ticket.directory)
        {
            continue;
        }
        let root = vmux_path::PathIdentity::resolve(&request.ticket.directory).into_path_buf();
        commands.spawn((
            Cwd(root),
            QueuedAliases {
                ticket: request.ticket.clone(),
                directory: request.directory.clone(),
            },
        ));
    }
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
        let task = request.start(&directory.0, wake.as_deref().map(|wake| wake.0.clone()));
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
        let task = request.start(&directory.0, wake.as_deref().map(|wake| wake.0.clone()));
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
        let task = request.start(&directory.0, wake.as_deref().map(|wake| wake.0.clone()));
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
    for (entity, mut task) in &mut tasks {
        let result = match &wake {
            Some(wake) => wake.poll(&mut task.task),
            None => future::block_on(future::poll_once(&mut task.task)),
        };
        let Some(result) = result else {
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
    for (entity, mut task) in &mut tasks {
        let result = match &wake {
            Some(wake) => wake.poll(&mut task.task),
            None => future::block_on(future::poll_once(&mut task.task)),
        };
        let Some(result) = result else {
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
    for (entity, mut task) in &mut tasks {
        let result = match &wake {
            Some(wake) => wake.poll(&mut task.task),
            None => future::block_on(future::poll_once(&mut task.task)),
        };
        let Some(result) = result else {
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
