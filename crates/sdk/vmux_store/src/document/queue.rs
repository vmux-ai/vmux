use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::component::Mutable;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde::de::DeserializeOwned;
use vmux_task::{IoTask, TaskError, TaskWake};

use crate::autosave::{Dirty, StorePath, StoreWriteResult};
use crate::file_store::{ActiveStorePaths, CanonicalStorePath, InFlightStoreIo, StoreScope};
use crate::state::{Phase, State};
use crate::storage::{DocumentReadOutcome, DocumentWriteOutcome};

use super::types::{
    ActiveDocumentLoad, ActiveDocumentSave, DocumentLoadOutput, DocumentLoaded, DocumentQueueOrder,
    DocumentRecovered, DocumentRuntime, DocumentSaveOutput, DocumentSaved, DocumentStoreError,
    DocumentStorePhase, DocumentStoreSet, DocumentStoreState, QueuedDocumentLoad,
    QueuedDocumentSave,
};

pub(super) struct DocumentQueuePlugin<T> {
    pub(super) migrate: Option<fn(u32, &str) -> Result<T, String>>,
    pub(super) marker: PhantomData<fn() -> T>,
}

impl<T> Plugin for DocumentQueuePlugin<T>
where
    T: Component<Mutability = Mutable> + Clone + Default + DeserializeOwned + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query::<&ActiveStorePaths>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Active store paths"), ActiveStorePaths::default()));
            app.add_observer(release_active_path);
        }
        let migrate = self.migrate;
        app.add_systems(
            Update,
            (collect_loads::<T>, collect_saves::<T>)
                .chain()
                .in_set(DocumentStoreSet::Collect)
                .ambiguous_with(DocumentStoreSet::Collect),
        )
        .add_systems(
            Update,
            (move |loads: Query<(Entity, &DocumentQueueOrder), With<QueuedDocumentLoad<T>>>,
                   saves: Query<(Entity, &DocumentQueueOrder), With<QueuedDocumentSave<T>>>,
                   mut commands: Commands| {
                let mut entries: Vec<(u64, Entity, bool)> = Vec::new();
                for (entity, order) in &loads {
                    entries.push((order.0, entity, true));
                }
                for (entity, order) in &saves {
                    entries.push((order.0, entity, false));
                }
                entries.sort_by_key(|(order, _, _)| *order);
                for (_, entity, is_load) in entries {
                    if is_load {
                        commands.queue(DispatchDocumentLoad::<T> {
                            entity,
                            migrate,
                            marker: PhantomData,
                        });
                    } else {
                        commands.queue(DispatchDocumentSave::<T> {
                            entity,
                            marker: PhantomData,
                        });
                    }
                }
            })
            .in_set(DocumentStoreSet::Dispatch),
        );
    }
}

fn release_active_path(
    trigger: On<Remove<InFlightStoreIo>>,
    paths: Query<&CanonicalStorePath>,
    mut active_paths: Query<&mut ActiveStorePaths>,
) {
    if let Ok(path) = paths.get(trigger.event_target())
        && let Ok(mut active) = active_paths.single_mut()
    {
        active.0.remove(&path.0);
    }
}

#[derive(SystemParam)]
struct DocumentLoadSink<'w, 's, T: Send + Sync + 'static> {
    loaded: MessageWriter<'w, DocumentLoaded<T>>,
    recovered: MessageWriter<'w, DocumentRecovered<T>>,
    wake: Option<Res<'w, TaskWake>>,
    commands: Commands<'w, 's>,
}

fn collect_loads<T>(
    completed: Query<
        (
            Entity,
            &CanonicalStorePath,
            &ActiveDocumentLoad<T>,
            Option<&DocumentLoadOutput<T>>,
            Option<&TaskError<DocumentLoadOutput<T>, DocumentStoreError>>,
        ),
        (
            Or<(
                Added<DocumentLoadOutput<T>>,
                Added<TaskError<DocumentLoadOutput<T>, DocumentStoreError>>,
            )>,
            Without<DocumentStoreState<T>>,
            Without<ActiveStorePaths>,
        ),
    >,
    mut docs: Query<
        (&mut T, &mut DocumentStoreState<T>, &mut DocumentRuntime<T>),
        Without<ActiveStorePaths>,
    >,
    mut active_paths: Query<&mut ActiveStorePaths, Without<DocumentStoreState<T>>>,
    mut owners: Query<(&StoreScope, &mut State), Without<DocumentStoreState<T>>>,
    mut sink: DocumentLoadSink<T>,
) where
    T: Component<Mutability = Mutable> + Clone + Default + Send + Sync + 'static,
{
    let (Ok((mut document, mut state, mut runtime)), Ok(mut active)) =
        (docs.single_mut(), active_paths.single_mut())
    else {
        return;
    };
    let mut emitted = false;
    for (entity, canonical, load, output, error) in &completed {
        active.0.remove(&canonical.0);
        sink.commands.entity(entity).despawn();
        let Some(owner) = state.owner else {
            continue;
        };
        let Ok((scope, mut auto_state)) = owners.get_mut(owner) else {
            continue;
        };
        if scope.0 != load.ticket {
            continue;
        }
        match (output, error) {
            (
                Some(DocumentLoadOutput(DocumentReadOutcome::Loaded {
                    value,
                    existed,
                    migrated_from,
                })),
                _,
            ) => {
                *document = value.clone();
                runtime.last_seen_tick = Some(document.last_changed());
                state.phase = DocumentStorePhase::Ready;
                state.loaded_revision = state.loaded_revision.saturating_add(1);
                state.last_error = None;
                auto_state.phase = Phase::Ready;
                auto_state.error = None;
                if migrated_from.is_some() {
                    state.dirty = true;
                    sink.commands
                        .trigger(Dirty::<DocumentStoreState<T>>::default());
                }
                sink.loaded.write(DocumentLoaded {
                    path: load.ticket.path.clone(),
                    existed: *existed,
                    migrated_from: *migrated_from,
                    result: Ok(()),
                    marker: PhantomData,
                });
                emitted = true;
            }
            (
                Some(DocumentLoadOutput(DocumentReadOutcome::Recovered {
                    value,
                    backup_path,
                    error,
                })),
                _,
            ) => {
                *document = value.clone();
                runtime.last_seen_tick = Some(document.last_changed());
                state.phase = DocumentStorePhase::Ready;
                state.loaded_revision = state.loaded_revision.saturating_add(1);
                state.last_error = Some(error.clone());
                state.last_backup = Some(backup_path.clone());
                auto_state.phase = Phase::Ready;
                auto_state.error = None;
                sink.recovered.write(DocumentRecovered {
                    path: load.ticket.path.clone(),
                    backup_path: backup_path.clone(),
                    error: error.clone(),
                    marker: PhantomData,
                });
                emitted = true;
            }
            (None, Some(task_error)) => {
                let err = task_error
                    .error()
                    .cloned()
                    .unwrap_or_else(|| DocumentStoreError::Io("load task panicked".into()));
                state.phase = DocumentStorePhase::Failed;
                state.last_error = Some(err.clone());
                auto_state.phase = Phase::Failed;
                auto_state.error = Some(err.to_string());
                sink.loaded.write(DocumentLoaded {
                    path: load.ticket.path.clone(),
                    existed: false,
                    migrated_from: None,
                    result: Err(err),
                    marker: PhantomData,
                });
                emitted = true;
            }
            (None, None) => {}
        }
    }
    if emitted && let Some(wake) = sink.wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn collect_saves<T>(
    completed: Query<
        (
            Entity,
            &CanonicalStorePath,
            &ActiveDocumentSave<T>,
            Option<&DocumentSaveOutput<T>>,
            Option<&TaskError<DocumentSaveOutput<T>, DocumentStoreError>>,
        ),
        (
            Or<(
                Added<DocumentSaveOutput<T>>,
                Added<TaskError<DocumentSaveOutput<T>, DocumentStoreError>>,
            )>,
            Without<DocumentStoreState<T>>,
            Without<ActiveStorePaths>,
        ),
    >,
    mut states: Query<&mut DocumentStoreState<T>, Without<ActiveStorePaths>>,
    mut active_paths: Query<&mut ActiveStorePaths, Without<DocumentStoreState<T>>>,
    owners: Query<(&StoreScope, &State), Without<DocumentStoreState<T>>>,
    wake: Option<Res<TaskWake>>,
    mut saved: MessageWriter<DocumentSaved<T>>,
    mut commands: Commands,
) where
    T: Send + Sync + 'static,
{
    let (Ok(mut state), Ok(mut active)) = (states.single_mut(), active_paths.single_mut()) else {
        return;
    };
    let mut emitted = false;
    for (entity, canonical, save, output, error) in &completed {
        active.0.remove(&canonical.0);
        commands.entity(entity).despawn();
        let (skipped, result) = match (output, error) {
            (Some(output), _) => (output.outcome.skipped, Ok(())),
            (None, Some(task_error)) => (
                false,
                Err(task_error
                    .error()
                    .cloned()
                    .unwrap_or_else(|| DocumentStoreError::Io("save task panicked".into()))),
            ),
            (None, None) => continue,
        };
        let is_current = state.owner.is_some_and(|owner| {
            owners
                .get(owner)
                .is_ok_and(|(scope, _)| scope.0 == save.ticket)
        });
        if is_current && let Some(owner) = state.owner {
            state.saving = false;
            match &result {
                Ok(()) => {
                    state.saved_revision = state.saved_revision.max(save.revision);
                    state.last_error = None;
                    if let Ok((_, auto_state)) = owners.get(owner) {
                        state.dirty = auto_state.dirty.is_some();
                    }
                    commands.trigger(StoreWriteResult::<DocumentStoreState<T>>::ok(
                        owner,
                        save.revision,
                    ));
                }
                Err(err) => {
                    state.last_error = Some(err.clone());
                    state.dirty = true;
                    commands.trigger(StoreWriteResult::<DocumentStoreState<T>>::err(
                        owner,
                        save.revision,
                        err.to_string(),
                    ));
                }
            }
        }
        saved.write(DocumentSaved {
            path: save.ticket.path.clone(),
            revision: save.revision,
            skipped,
            result,
            marker: PhantomData,
        });
        emitted = true;
    }
    if emitted && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

struct DispatchDocumentLoad<T> {
    entity: Entity,
    migrate: Option<fn(u32, &str) -> Result<T, String>>,
    marker: PhantomData<fn() -> T>,
}

impl<T: Default + DeserializeOwned + Send + Sync + 'static> Command for DispatchDocumentLoad<T> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some((canonical, ticket, spec)) = world
            .get::<CanonicalStorePath>(self.entity)
            .zip(world.get::<QueuedDocumentLoad<T>>(self.entity))
            .map(|(c, q)| (c.0.clone(), q.ticket.clone(), q.spec.clone()))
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
        let migrate = self.migrate;
        if let Ok(mut entity) = world.get_entity_mut(self.entity) {
            entity
                .remove::<(DocumentQueueOrder, QueuedDocumentLoad<T>)>()
                .insert((
                    InFlightStoreIo,
                    ActiveDocumentLoad::<T> {
                        ticket,
                        marker: PhantomData,
                    },
                    IoTask::<DocumentLoadOutput<T>, DocumentStoreError>::spawn(async move {
                        DocumentReadOutcome::<T>::try_from((spec, migrate)).map(DocumentLoadOutput)
                    }),
                ));
        } else if let Some(mut active) = world.get_mut::<ActiveStorePaths>(active_entity) {
            active.0.remove(&canonical);
        }
    }
}

pub(super) struct DispatchDocumentSave<T> {
    pub(super) entity: Entity,
    pub(super) marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Command for DispatchDocumentSave<T> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some((canonical, ticket, revision, spec, allow_retired_scope)) = world
            .get::<CanonicalStorePath>(self.entity)
            .zip(world.get::<QueuedDocumentSave<T>>(self.entity))
            .map(|(c, q)| {
                (
                    c.0.clone(),
                    q.ticket.clone(),
                    q.revision,
                    q.spec.clone(),
                    q.allow_retired_scope,
                )
            })
        else {
            return;
        };
        let valid_owner = allow_retired_scope
            || world
                .get::<StorePath>(ticket.owner)
                .zip(world.get::<StoreScope>(ticket.owner))
                .is_some_and(|(path, scope)| path.0 == ticket.path && scope.0 == ticket);
        if !valid_owner {
            world.write_message(DocumentSaved::<T> {
                path: ticket.path.clone(),
                revision,
                skipped: false,
                result: Err(DocumentStoreError::StaleTicket),
                marker: PhantomData,
            });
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
            entity
                .remove::<(DocumentQueueOrder, QueuedDocumentSave<T>)>()
                .insert((
                    InFlightStoreIo,
                    ActiveDocumentSave::<T> {
                        ticket,
                        revision,
                        marker: PhantomData,
                    },
                    IoTask::<DocumentSaveOutput<T>, DocumentStoreError>::spawn(async move {
                        DocumentWriteOutcome::try_from(spec).map(|outcome| DocumentSaveOutput {
                            outcome,
                            marker: PhantomData,
                        })
                    }),
                ));
        } else if let Some(mut active) = world.get_mut::<ActiveStorePaths>(active_entity) {
            active.0.remove(&canonical);
        }
    }
}
