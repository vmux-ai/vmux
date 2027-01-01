use std::collections::HashSet;
use std::io::ErrorKind;
use std::panic::{AssertUnwindSafe, catch_unwind};
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
use std::task::Waker;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use ron::ser;
use vmux_ecs::{OperationBundle, OperationState};
use vmux_job::worker::{Lane, SpawnError, WorkerRuntime, WorkerTask};

use crate::host::fold_preferences::{
    FileId, FoldSet, LoadCompleted, LoadRequest, Root, SaveCompleted, SaveRequest, Scope, Snapshot,
    Ticket,
};
use crate::platform::{BoundedRegularUtf8File, WrittenFile};

const MAX_FOLD_STORE_BYTES: u64 = 2 * 1024 * 1024;

pub(crate) struct FilesystemPlugin;

impl Plugin for FilesystemPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WorkerRuntime>()
            .add_systems(Update, (loaded, saved).before(FoldSet::Restore))
            .add_systems(
                Update,
                (queue_loads, queue_saves, load, save)
                    .chain()
                    .after(FoldSet::Save)
                    .before(FoldSet::Project),
            );
    }
}

#[derive(Resource, Clone)]
pub(crate) struct FileWake(pub(crate) Waker);

#[cfg(test)]
pub(crate) struct FileStore;

#[cfg(test)]
impl FileStore {
    pub(crate) fn read(path: &Path) -> Result<Snapshot, String> {
        let source = match BoundedRegularUtf8File::try_from((path, MAX_FOLD_STORE_BYTES))
            .map(|file| file.0)
        {
            Ok(source) => source,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(Snapshot::default());
            }
            Err(error) => return Err(error.to_string()),
        };
        ron::from_str(&source).map_err(|error| error.to_string())
    }

    pub(crate) fn write(path: &Path, snapshot: &Snapshot) -> Result<(), String> {
        let source = ser::to_string(snapshot).map_err(|error| error.to_string())?;
        WrittenFile::try_from((path, source.as_bytes()))
            .map(|written| written.0)
            .map_err(|error| error.to_string())
    }
}

#[derive(Component)]
struct Load(Ticket);

#[derive(Component)]
struct Save(SaveRequest);

#[derive(Component)]
struct Loading(WorkerTask<Result<Snapshot, String>>);

#[derive(Component)]
struct Saving(WorkerTask<Result<(), String>>);

fn queue_loads(
    mut reads: PopulatedMessageReader<LoadRequest>,
    roots: Query<(Entity, &Root, &Scope)>,
    wake: Option<Res<FileWake>>,
    mut completed: MessageWriter<LoadCompleted>,
    mut commands: Commands,
) {
    for request in reads.read() {
        let ticket = &request.0;
        if !roots
            .get(ticket.owner)
            .is_ok_and(|(_, root, scope)| root.0 == ticket.path && scope.0 == *ticket)
        {
            continue;
        }
        let path = PathBuf::from(vmux_path::PathIdentity::resolve(&ticket.path));
        if roots.iter().any(|(owner, root, _)| {
            owner != ticket.owner && vmux_path::PathIdentity::resolve(&root.0).as_path() == path
        }) {
            completed.write(LoadCompleted {
                ticket: ticket.clone(),
                result: Err("fold store path has multiple owners".into()),
            });
            if let Some(wake) = &wake {
                let _ = catch_unwind(AssertUnwindSafe(|| wake.0.wake_by_ref()));
            }
            continue;
        }
        commands.spawn((
            OperationBundle::named("editor.fold.load"),
            Name::new("Load fold preferences"),
            FileId(path),
            Load(ticket.clone()),
        ));
    }
}

fn queue_saves(
    mut writes: PopulatedMessageReader<SaveRequest>,
    roots: Query<(&Root, &Scope)>,
    mut commands: Commands,
) {
    for request in writes.read() {
        let ticket = &request.ticket;
        if !roots
            .get(ticket.owner)
            .is_ok_and(|(root, scope)| root.0 == ticket.path && scope.0 == *ticket)
        {
            continue;
        }
        let path = PathBuf::from(vmux_path::PathIdentity::resolve(&ticket.path));
        commands.spawn((
            OperationBundle::named("editor.fold.save"),
            Name::new("Save fold preferences"),
            FileId(path),
            Save(request.clone()),
        ));
    }
}

fn load(
    queued: Populated<(Entity, &FileId, &Load, &OperationState), Without<Loading>>,
    active: Query<&FileId, Or<(With<Loading>, With<Saving>)>>,
    roots: Query<(&Root, &Scope)>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<FileWake>>,
    mut completed: MessageWriter<LoadCompleted>,
    mut commands: Commands,
) {
    let mut occupied = HashSet::new();
    for path in &active {
        occupied.insert(path.0.clone());
    }
    for (entity, path, queued, state) in &queued {
        let ticket = &queued.0;
        if *state != OperationState::Pending
            || !roots
                .get(ticket.owner)
                .is_ok_and(|(root, scope)| root.0 == ticket.path && scope.0 == *ticket)
        {
            commands.entity(entity).despawn();
            continue;
        }
        if !occupied.insert(path.0.clone()) {
            continue;
        }
        let path = path.0.clone();
        match WorkerTask::try_from((
            &runtime.0,
            Lane::Short,
            wake.as_ref().map(|wake| wake.0.clone()),
            move || {
                let source = match BoundedRegularUtf8File::try_from((&path, MAX_FOLD_STORE_BYTES))
                    .map(|file| file.0)
                {
                    Ok(source) => source,
                    Err(error) if error.kind() == ErrorKind::NotFound => {
                        return Ok(Snapshot::default());
                    }
                    Err(error) => return Err(error.to_string()),
                };
                ron::from_str(&source).map_err(|error| error.to_string())
            },
        )) {
            Ok(task) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Running, Loading(task)));
            }
            Err(SpawnError::Full) => {}
            Err(error) => {
                completed.write(LoadCompleted {
                    ticket: ticket.clone(),
                    result: Err(error.to_string()),
                });
                if let Some(wake) = &wake {
                    let _ = catch_unwind(AssertUnwindSafe(|| wake.0.wake_by_ref()));
                }
                commands.entity(entity).despawn();
            }
        }
    }
}

fn save(
    queued: Populated<(Entity, &FileId, &Save, &OperationState), Without<Saving>>,
    active: Query<&FileId, Or<(With<Loading>, With<Saving>)>>,
    roots: Query<(&Root, &Scope)>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<FileWake>>,
    mut completed: MessageWriter<SaveCompleted>,
    mut commands: Commands,
) {
    let mut occupied = HashSet::new();
    for path in &active {
        occupied.insert(path.0.clone());
    }
    for (entity, path, queued, state) in &queued {
        let request = &queued.0;
        let ticket = &request.ticket;
        if *state != OperationState::Pending
            || !roots
                .get(ticket.owner)
                .is_ok_and(|(root, scope)| root.0 == ticket.path && scope.0 == *ticket)
        {
            commands.entity(entity).despawn();
            continue;
        }
        if !occupied.insert(path.0.clone()) {
            continue;
        }
        let path = path.0.clone();
        let snapshot = request.snapshot.clone();
        match WorkerTask::try_from((
            &runtime.0,
            Lane::Short,
            wake.as_ref().map(|wake| wake.0.clone()),
            move || {
                let source = ser::to_string(&snapshot).map_err(|error| error.to_string())?;
                WrittenFile::try_from((&path, source.as_bytes()))
                    .map(|written| written.0)
                    .map_err(|error| error.to_string())
            },
        )) {
            Ok(task) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Running, Saving(task)));
            }
            Err(SpawnError::Full) => {}
            Err(error) => {
                completed.write(SaveCompleted {
                    ticket: ticket.clone(),
                    operation: request.operation,
                    revision: request.revision,
                    result: Err(error.to_string()),
                });
                if let Some(wake) = &wake {
                    let _ = catch_unwind(AssertUnwindSafe(|| wake.0.wake_by_ref()));
                }
                commands.entity(entity).despawn();
            }
        }
    }
}

fn loaded(
    mut tasks: Populated<(Entity, &Load, &mut Loading)>,
    mut loaded: MessageWriter<LoadCompleted>,
    mut commands: Commands,
) {
    for (entity, request, mut loading) in &mut tasks {
        if !bool::from(&loading.0) {
            continue;
        }
        let result = match loading.0.next() {
            Some(Ok(result)) => result,
            Some(Err(_)) => Err("fold filesystem worker panicked".into()),
            None => Err("fold filesystem worker disconnected".into()),
        };
        loaded.write(LoadCompleted {
            ticket: request.0.clone(),
            result,
        });
        commands.entity(entity).despawn();
    }
}

fn saved(
    mut tasks: Populated<(Entity, &Save, &mut Saving)>,
    mut saved: MessageWriter<SaveCompleted>,
    mut commands: Commands,
) {
    for (entity, request, mut saving) in &mut tasks {
        if !bool::from(&saving.0) {
            continue;
        }
        let result = match saving.0.next() {
            Some(Ok(result)) => result,
            Some(Err(_)) => Err("fold filesystem worker panicked".into()),
            None => Err("fold filesystem worker disconnected".into()),
        };
        saved.write(SaveCompleted {
            ticket: request.0.ticket.clone(),
            operation: request.0.operation,
            revision: request.0.revision,
            result,
        });
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests;
