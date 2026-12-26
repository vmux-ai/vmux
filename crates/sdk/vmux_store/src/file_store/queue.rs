use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_path::PathIdentity;
use vmux_task::{IoTask, TaskError, TaskWake};

use crate::autosave::StorePath;

use super::types::{
    ActiveStorePaths, CanonicalStorePath, FileLoadRequest, FileLoadResult, FileSaveRequest,
    FileSaveResult, FileStoreCodec, FileStoreError, FileStoreSet, InFlightStoreIo, LoadedSnapshot,
    QueueOrder, SavedSnapshot, StoreScope, StoreTicket,
};

pub(super) struct FileStoreQueuePlugin<S: FileStoreCodec>(PhantomData<fn() -> S>);

impl<S: FileStoreCodec> Default for FileStoreQueuePlugin<S> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<S: FileStoreCodec> Plugin for FileStoreQueuePlugin<S> {
    fn build(&self, app: &mut App) {
        app.add_observer(release_scope::<S>)
            .add_systems(
                Update,
                (collect_loads::<S>, collect_saves::<S>).in_set(FileStoreSet::Collect),
            )
            .add_systems(
                Update,
                (admit_loads::<S>, admit_saves::<S>)
                    .chain()
                    .in_set(FileStoreSet::Admit),
            )
            .add_systems(Update, dispatch::<S>.in_set(FileStoreSet::Dispatch));
    }
}

#[derive(Component, Clone, Copy)]
pub(super) struct QueuedOrder(u64);

#[derive(Component)]
pub(super) struct QueuedLoad<S: FileStoreCodec> {
    ticket: StoreTicket,
    marker: PhantomData<fn() -> S>,
}

#[derive(Component)]
pub(super) struct QueuedSave<S: FileStoreCodec> {
    ticket: StoreTicket,
    revision: u64,
    snapshot: S::Snapshot,
}

#[derive(Component)]
pub(super) struct ActiveLoad<S: FileStoreCodec> {
    ticket: StoreTicket,
    marker: PhantomData<fn() -> S>,
}

#[derive(Component)]
pub(super) struct ActiveSave<S: FileStoreCodec> {
    ticket: StoreTicket,
    revision: u64,
    marker: PhantomData<fn() -> S>,
}

fn release_scope<S: FileStoreCodec>(
    trigger: On<Remove<StoreScope>>,
    scopes: Query<&StoreScope>,
    loads: Query<(Entity, &QueuedLoad<S>)>,
    saves: Query<(Entity, &QueuedSave<S>)>,
    wake: Option<Res<TaskWake>>,
    mut save_results: MessageWriter<FileSaveResult<S>>,
    mut commands: Commands,
) {
    let owner = trigger.event_target();
    let ticket = scopes.get(owner).ok().map(|scope| &scope.0);
    for (entity, load) in &loads {
        if load.ticket.owner == owner && ticket.is_none_or(|current| load.ticket == *current) {
            commands.entity(entity).despawn();
        }
    }
    let mut emitted = false;
    for (entity, save) in &saves {
        if save.ticket.owner == owner && ticket.is_none_or(|current| save.ticket == *current) {
            save_results.write(FileSaveResult::new(
                save.ticket.clone(),
                save.revision,
                Err(FileStoreError::StaleTicket),
            ));
            emitted = true;
            commands.entity(entity).despawn();
        }
    }
    if emitted && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn admit_loads<S: FileStoreCodec>(
    mut requests: MessageReader<FileLoadRequest<S>>,
    roots: Query<(Entity, &StorePath, &StoreScope)>,
    mut orders: Query<&mut QueueOrder<S>>,
    mut results: MessageWriter<FileLoadResult<S>>,
    wake: Option<Res<TaskWake>>,
    mut commands: Commands,
) {
    let Ok(mut order) = orders.single_mut() else {
        return;
    };
    for request in requests.read() {
        let ticket = &request.ticket;
        if !roots
            .get(ticket.owner)
            .is_ok_and(|(_, path, scope)| path.0 == ticket.path && scope.0 == *ticket)
        {
            continue;
        }
        let canonical = std::path::PathBuf::from(PathIdentity::resolve(&ticket.path));
        if roots.iter().any(|(owner, path, _)| {
            owner != ticket.owner && PathIdentity::resolve(&path.0).as_path() == canonical
        }) {
            results.write(FileLoadResult {
                ticket: ticket.clone(),
                result: Err(FileStoreError::DuplicateOwner),
            });
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            continue;
        }
        commands.spawn((
            CanonicalStorePath(canonical),
            QueuedOrder({
                order.next = order.next.saturating_add(1);
                order.next
            }),
            QueuedLoad::<S> {
                ticket: ticket.clone(),
                marker: PhantomData,
            },
        ));
    }
}

fn admit_saves<S: FileStoreCodec>(
    mut requests: MessageReader<FileSaveRequest<S>>,
    roots: Query<(Entity, &StorePath, &StoreScope)>,
    mut orders: Query<&mut QueueOrder<S>>,
    mut results: MessageWriter<FileSaveResult<S>>,
    wake: Option<Res<TaskWake>>,
    mut commands: Commands,
) {
    let Ok(mut order) = orders.single_mut() else {
        return;
    };
    for request in requests.read() {
        let ticket = &request.ticket;
        if !roots
            .get(ticket.owner)
            .is_ok_and(|(_, path, scope)| path.0 == ticket.path && scope.0 == *ticket)
        {
            results.write(FileSaveResult::new(
                ticket.clone(),
                request.revision,
                Err(FileStoreError::StaleTicket),
            ));
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            continue;
        }
        let canonical = std::path::PathBuf::from(PathIdentity::resolve(&ticket.path));
        if roots.iter().any(|(owner, path, _)| {
            owner != ticket.owner && PathIdentity::resolve(&path.0).as_path() == canonical
        }) {
            results.write(FileSaveResult::new(
                ticket.clone(),
                request.revision,
                Err(FileStoreError::DuplicateOwner),
            ));
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            continue;
        }
        commands.spawn((
            CanonicalStorePath(canonical),
            QueuedOrder({
                order.next = order.next.saturating_add(1);
                order.next
            }),
            QueuedSave::<S> {
                ticket: ticket.clone(),
                revision: request.revision,
                snapshot: request.snapshot.clone(),
            },
        ));
    }
}

fn dispatch<S: FileStoreCodec>(
    loads: Query<(Entity, &CanonicalStorePath, &QueuedOrder, &QueuedLoad<S>)>,
    saves: Query<(Entity, &CanonicalStorePath, &QueuedOrder, &QueuedSave<S>)>,
    mut commands: Commands,
) {
    let mut entries: Vec<(u64, Entity, bool)> = Vec::new();
    for (entity, _, order, _) in &loads {
        entries.push((order.0, entity, true));
    }
    for (entity, _, order, _) in &saves {
        entries.push((order.0, entity, false));
    }
    entries.sort_by_key(|(order, _, _)| *order);

    for (_, entity, is_load) in entries {
        if is_load {
            commands.queue(DispatchQueuedLoad::<S> {
                entity,
                marker: PhantomData,
            });
        } else {
            commands.queue(DispatchQueuedSave::<S> {
                entity,
                marker: PhantomData,
            });
        }
    }
}

struct DispatchQueuedLoad<S: FileStoreCodec> {
    entity: Entity,
    marker: PhantomData<fn() -> S>,
}

impl<S: FileStoreCodec> Command for DispatchQueuedLoad<S> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some((canonical, ticket)) = world
            .get::<CanonicalStorePath>(self.entity)
            .zip(world.get::<QueuedLoad<S>>(self.entity))
            .map(|(c, q)| (c.0.clone(), q.ticket.clone()))
        else {
            return;
        };
        let valid_owner = world
            .get::<StorePath>(ticket.owner)
            .zip(world.get::<StoreScope>(ticket.owner))
            .is_some_and(|(path, scope)| path.0 == ticket.path && scope.0 == ticket);
        if !valid_owner {
            if let Ok(entity) = world.get_entity_mut(self.entity) {
                entity.despawn();
            }
            return;
        }
        let Some(active_entity) = world
            .query_filtered::<Entity, With<ActiveStorePaths>>()
            .iter(world)
            .next()
        else {
            return;
        };
        if !world
            .get_mut::<ActiveStorePaths>(active_entity)
            .is_some_and(|mut active| active.0.insert(canonical.clone()))
        {
            return;
        }
        if let Ok(mut entity) = world.get_entity_mut(self.entity) {
            entity.remove::<(QueuedOrder, QueuedLoad<S>)>().insert((
                InFlightStoreIo,
                ActiveLoad::<S> {
                    ticket,
                    marker: PhantomData,
                },
                IoTask::spawn(async move {
                    S::read(&canonical)
                        .map(LoadedSnapshot::<S>)
                        .map_err(|error| error.to_string())
                }),
            ));
        } else if let Some(mut active) = world.get_mut::<ActiveStorePaths>(active_entity) {
            active.0.remove(&canonical);
        }
    }
}

struct DispatchQueuedSave<S: FileStoreCodec> {
    entity: Entity,
    marker: PhantomData<fn() -> S>,
}

impl<S: FileStoreCodec> Command for DispatchQueuedSave<S> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some((canonical, ticket, revision, snapshot)) = world
            .get::<CanonicalStorePath>(self.entity)
            .zip(world.get::<QueuedSave<S>>(self.entity))
            .map(|(c, q)| {
                (
                    c.0.clone(),
                    q.ticket.clone(),
                    q.revision,
                    q.snapshot.clone(),
                )
            })
        else {
            return;
        };
        let valid_owner = world
            .get::<StorePath>(ticket.owner)
            .zip(world.get::<StoreScope>(ticket.owner))
            .is_some_and(|(path, scope)| path.0 == ticket.path && scope.0 == ticket);
        if !valid_owner {
            world.write_message(FileSaveResult::<S>::new(
                ticket,
                revision,
                Err(FileStoreError::StaleTicket),
            ));
            if let Some(wake) = world.get_resource::<TaskWake>() {
                wake.0.wake_by_ref();
            }
            if let Ok(entity) = world.get_entity_mut(self.entity) {
                entity.despawn();
            }
            return;
        }
        let Some(active_entity) = world
            .query_filtered::<Entity, With<ActiveStorePaths>>()
            .iter(world)
            .next()
        else {
            return;
        };
        if !world
            .get_mut::<ActiveStorePaths>(active_entity)
            .is_some_and(|mut active| active.0.insert(canonical.clone()))
        {
            return;
        }
        if let Ok(mut entity) = world.get_entity_mut(self.entity) {
            entity.remove::<(QueuedOrder, QueuedSave<S>)>().insert((
                InFlightStoreIo,
                ActiveSave::<S> {
                    ticket,
                    revision,
                    marker: PhantomData,
                },
                IoTask::spawn(async move {
                    S::write(&canonical, &snapshot)
                        .map(|()| SavedSnapshot::<S>(PhantomData))
                        .map_err(|error| error.to_string())
                }),
            ));
        } else if let Some(mut active) = world.get_mut::<ActiveStorePaths>(active_entity) {
            active.0.remove(&canonical);
        }
    }
}

fn collect_loads<S: FileStoreCodec>(
    completed: Query<
        (
            Entity,
            &CanonicalStorePath,
            &ActiveLoad<S>,
            Option<&LoadedSnapshot<S>>,
            Option<&TaskError<LoadedSnapshot<S>>>,
        ),
        Or<(
            Added<LoadedSnapshot<S>>,
            Added<TaskError<LoadedSnapshot<S>>>,
        )>,
    >,
    mut active_paths: Query<&mut ActiveStorePaths>,
    wake: Option<Res<TaskWake>>,
    mut results: MessageWriter<FileLoadResult<S>>,
    mut commands: Commands,
) {
    let Ok(mut active) = active_paths.single_mut() else {
        return;
    };
    let mut emitted = false;
    for (entity, canonical, load, snapshot, error) in &completed {
        let result = match (snapshot, error) {
            (Some(snapshot), _) => Ok(snapshot.0.clone()),
            (None, Some(error)) => Err(FileStoreError::Io(error.to_string())),
            (None, None) => continue,
        };
        active.0.remove(&canonical.0);
        results.write(FileLoadResult {
            ticket: load.ticket.clone(),
            result,
        });
        emitted = true;
        commands.entity(entity).despawn();
    }
    if emitted && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn collect_saves<S: FileStoreCodec>(
    completed: Query<
        (
            Entity,
            &CanonicalStorePath,
            &ActiveSave<S>,
            Option<&SavedSnapshot<S>>,
            Option<&TaskError<SavedSnapshot<S>>>,
        ),
        Or<(Added<SavedSnapshot<S>>, Added<TaskError<SavedSnapshot<S>>>)>,
    >,
    mut active_paths: Query<&mut ActiveStorePaths>,
    wake: Option<Res<TaskWake>>,
    mut results: MessageWriter<FileSaveResult<S>>,
    mut commands: Commands,
) {
    let Ok(mut active) = active_paths.single_mut() else {
        return;
    };
    let mut emitted = false;
    for (entity, canonical, save, saved, error) in &completed {
        let result = match (saved, error) {
            (Some(_), _) => Ok(()),
            (None, Some(error)) => Err(FileStoreError::Io(error.to_string())),
            (None, None) => continue,
        };
        active.0.remove(&canonical.0);
        results.write(FileSaveResult::new(
            save.ticket.clone(),
            save.revision,
            result,
        ));
        emitted = true;
        commands.entity(entity).despawn();
    }
    if emitted && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}
