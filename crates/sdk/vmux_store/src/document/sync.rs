use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use serde::{Serialize, de::DeserializeOwned};
use vmux_path::PathIdentity;

use crate::autosave::{
    AutoSave, AutoSavePaused, AutoSavePolicy, Dirty, StorePath, StoreWriteRequest, StoreWriteResult,
};
use crate::state::{Phase, State};
use crate::storage::{DocumentLoadSpec, DocumentWriteOutcome, DocumentWriteSpec};
use crate::ticket::{CanonicalStorePath, StoreScope, StoreTicket, StoreTicketClock};

use super::queue::DispatchDocumentSave;
use super::types::{
    DocumentFlushRequest, DocumentLoaded, DocumentQueueOrder, DocumentReloadRequest,
    DocumentRuntime, DocumentSaved, DocumentStoreConfig, DocumentStoreError, DocumentStorePhase,
    DocumentStoreSet, DocumentStoreState, QueuedDocumentLoad, QueuedDocumentSave,
};

#[vmux_macro::phantom_default]
pub(super) struct DocumentSyncPlugin<T>(PhantomData<fn() -> T>);

#[vmux_macro::system_set]
enum DocumentSyncPhase {
    Path,
    Requests,
}

impl<T> Plugin for DocumentSyncPlugin<T>
where
    T: Component + Clone + Default + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        app.add_observer(on_write_request::<T>)
            .configure_sets(
                Update,
                (DocumentSyncPhase::Path, DocumentSyncPhase::Requests)
                    .chain()
                    .in_set(DocumentStoreSet::Sync),
            )
            .add_systems(
                Update,
                (flush_prior_path::<T>, apply_path::<T>, apply_policy::<T>)
                    .chain()
                    .in_set(DocumentSyncPhase::Path)
                    .ambiguous_with(DocumentStoreSet::Sync),
            )
            .add_systems(
                Update,
                (reload_requested::<T>, flush_requested::<T>)
                    .chain()
                    .in_set(DocumentSyncPhase::Requests)
                    .ambiguous_with(DocumentStoreSet::Sync),
            )
            .add_systems(
                PostUpdate,
                track_changes::<T>.in_set(DocumentStoreSet::Track),
            );
    }
}

fn flush_prior_path<T>(
    mut docs: Query<(
        &DocumentStoreConfig<T>,
        Ref<T>,
        &DocumentStoreState<T>,
        &mut DocumentRuntime<T>,
    )>,
    mut owners: Query<(&mut State, &StoreScope), Without<DocumentStoreState<T>>>,
    mut commands: Commands,
) where
    T: Component + Serialize + Send + Sync + 'static,
{
    let Ok((config, document, state, mut runtime)) = docs.single_mut() else {
        return;
    };
    if config.path == state.active_path {
        return;
    }
    let (Some(old_path), Some(owner)) = (state.active_path.as_ref(), state.owner) else {
        return;
    };
    if state.phase != DocumentStorePhase::Ready {
        return;
    }
    let Ok((mut auto_state, old_scope)) = owners.get_mut(owner) else {
        return;
    };
    let doc_dirty = state.dirty
        || auto_state.dirty.is_some()
        || (config.auto_save_on_change && Some(document.last_changed()) != runtime.last_seen_tick);
    if !doc_dirty {
        return;
    }
    let revision = auto_state.dirty.take().unwrap_or_else(|| {
        auto_state
            .loaded
            .unwrap_or_default()
            .max(auto_state.saving.unwrap_or_default())
            .saturating_add(1)
    });
    if let Ok(spec) = DocumentWriteSpec::try_from((old_path.clone(), config, &*document)) {
        let canonical = PathBuf::from(PathIdentity::resolve(old_path));
        runtime.next_order = runtime.next_order.saturating_add(1);
        commands.spawn((
            CanonicalStorePath(canonical),
            DocumentQueueOrder(runtime.next_order),
            QueuedDocumentSave::<T> {
                ticket: old_scope.0.clone(),
                revision,
                spec,
                allow_retired_scope: true,
                marker: PhantomData,
            },
        ));
    }
}

fn apply_path<T>(
    mut docs: Query<(
        &DocumentStoreConfig<T>,
        Ref<T>,
        &mut DocumentStoreState<T>,
        &mut DocumentRuntime<T>,
    )>,
    mut ticket_clock: ResMut<StoreTicketClock>,
    mut owners: Query<
        (&mut StorePath, &mut AutoSavePolicy, &mut State),
        Without<DocumentStoreState<T>>,
    >,
    mut commands: Commands,
) where
    T: Component + Clone + Default + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    let Ok((config, document, mut state, mut runtime)) = docs.single_mut() else {
        return;
    };
    if config.path == state.active_path {
        return;
    }
    let Some(new_path) = config.path.clone() else {
        if let Some(owner) = state.owner {
            commands.entity(owner).remove::<StoreScope>();
        }
        state.active_path = None;
        state.phase = DocumentStorePhase::Idle;
        state.dirty = false;
        state.saving = false;
        return;
    };
    let policy = AutoSavePolicy {
        debounce: config.debounce,
        periodic: config.periodic,
        retry: config.retry,
    };
    let owner = match state.owner {
        Some(owner) => owner,
        None => {
            let entity = commands
                .spawn((
                    Name::new("Document store"),
                    AutoSave::<DocumentStoreState<T>>::default(),
                    StorePath(new_path.clone()),
                    policy,
                ))
                .id();
            state.owner = Some(entity);
            entity
        }
    };
    let ticket = StoreTicket::from((&mut *ticket_clock, owner, new_path.clone()));
    let (next_phase, auto_phase) = if config.auto_load {
        (DocumentStorePhase::Loading, Phase::Materialize)
    } else {
        (DocumentStorePhase::Ready, Phase::Ready)
    };
    if let Ok((mut store_path, mut store_policy, mut auto_state)) = owners.get_mut(owner) {
        store_path.0 = new_path.clone();
        *store_policy = policy;
        auto_state.phase = auto_phase;
        auto_state.dirty = None;
        auto_state.saving = None;
        auto_state.error = None;
    } else {
        commands.entity(owner).insert(State {
            phase: auto_phase,
            ..Default::default()
        });
    }
    commands.entity(owner).insert(StoreScope(ticket.clone()));
    state.active_path = Some(new_path.clone());
    state.phase = next_phase;
    state.dirty = false;
    state.saving = false;
    state.last_error = None;
    if config.auto_load {
        let canonical = PathBuf::from(PathIdentity::resolve(&new_path));
        runtime.next_order = runtime.next_order.saturating_add(1);
        commands.spawn((
            CanonicalStorePath(canonical),
            DocumentQueueOrder(runtime.next_order),
            QueuedDocumentLoad::<T> {
                ticket,
                spec: DocumentLoadSpec {
                    path: new_path,
                    format: config.format,
                    schema_version: config.schema_version,
                    max_bytes: config.max_bytes,
                    recover_corrupt: config.recover_corrupt,
                },
                marker: PhantomData,
            },
        ));
    } else {
        runtime.last_seen_tick = Some(document.last_changed());
    }
}

fn apply_policy<T>(
    docs: Query<(Ref<DocumentStoreConfig<T>>, &DocumentStoreState<T>)>,
    mut owners: Query<&mut AutoSavePolicy, Without<DocumentStoreState<T>>>,
    mut commands: Commands,
) where
    T: Send + Sync + 'static,
{
    let Ok((config, state)) = docs.single() else {
        return;
    };
    if !config.is_changed() {
        return;
    }
    let Some(owner) = state.owner else {
        return;
    };
    if let Ok(mut policy) = owners.get_mut(owner) {
        *policy = AutoSavePolicy {
            debounce: config.debounce,
            periodic: config.periodic,
            retry: config.retry,
        };
    }
    if config.paused {
        commands.entity(owner).insert(AutoSavePaused);
    } else {
        commands.entity(owner).remove::<AutoSavePaused>();
    }
}

fn reload_requested<T>(
    mut requests: MessageReader<DocumentReloadRequest<T>>,
    mut docs: Query<(
        &DocumentStoreConfig<T>,
        &mut DocumentStoreState<T>,
        &mut DocumentRuntime<T>,
    )>,
    mut owners: Query<(&StoreScope, &mut State), Without<DocumentStoreState<T>>>,
    mut loaded: MessageWriter<DocumentLoaded<T>>,
    mut commands: Commands,
) where
    T: Send + Sync + 'static,
{
    if requests.read().count() == 0 {
        return;
    }
    let Ok((config, mut state, mut runtime)) = docs.single_mut() else {
        return;
    };
    let Some(path) = config.path.clone() else {
        loaded.write(DocumentLoaded {
            path: PathBuf::new(),
            existed: false,
            migrated_from: None,
            result: Err(DocumentStoreError::Io(
                "document store path is not configured".into(),
            )),
            marker: PhantomData,
        });
        return;
    };
    let Some(owner) = state.owner else {
        return;
    };
    let Ok((scope, mut auto_state)) = owners.get_mut(owner) else {
        return;
    };
    state.phase = DocumentStorePhase::Loading;
    auto_state.phase = Phase::Materialize;
    let canonical = PathBuf::from(PathIdentity::resolve(&path));
    runtime.next_order = runtime.next_order.saturating_add(1);
    commands.spawn((
        CanonicalStorePath(canonical),
        DocumentQueueOrder(runtime.next_order),
        QueuedDocumentLoad::<T> {
            ticket: scope.0.clone(),
            spec: DocumentLoadSpec {
                path,
                format: config.format,
                schema_version: config.schema_version,
                max_bytes: config.max_bytes,
                recover_corrupt: config.recover_corrupt,
            },
            marker: PhantomData,
        },
    ));
}

fn flush_requested<T>(
    mut requests: MessageReader<DocumentFlushRequest<T>>,
    mut docs: Query<(
        &DocumentStoreConfig<T>,
        Ref<T>,
        &mut DocumentStoreState<T>,
        &mut DocumentRuntime<T>,
    )>,
    mut owners: Query<(&StoreScope, &mut State), Without<DocumentStoreState<T>>>,
    mut saved: MessageWriter<DocumentSaved<T>>,
    mut commands: Commands,
) where
    T: Component + Serialize + Send + Sync + 'static,
{
    if requests.read().count() == 0 {
        return;
    }
    let Ok((config, document, mut state, mut runtime)) = docs.single_mut() else {
        return;
    };
    let Some(path) = config.path.clone() else {
        saved.write(DocumentSaved {
            path: PathBuf::new(),
            revision: 0,
            skipped: false,
            result: Err(DocumentStoreError::Io(
                "document store path is not configured".into(),
            )),
            marker: PhantomData,
        });
        return;
    };
    let Some(owner) = state.owner else {
        return;
    };
    let Ok((scope, mut auto_state)) = owners.get_mut(owner) else {
        return;
    };
    runtime.last_seen_tick = Some(document.last_changed());
    let revision = auto_state.dirty.take().unwrap_or_else(|| {
        auto_state
            .loaded
            .unwrap_or_default()
            .max(auto_state.saving.unwrap_or_default())
            .saturating_add(1)
    });
    let spec = match DocumentWriteSpec::try_from((path.clone(), config, &*document)) {
        Ok(spec) => spec,
        Err(err) => {
            state.last_error = Some(err.clone());
            saved.write(DocumentSaved {
                path,
                revision,
                skipped: false,
                result: Err(err),
                marker: PhantomData,
            });
            return;
        }
    };
    auto_state.saving = Some(revision);
    state.saving = true;
    state.dirty = false;
    let canonical = PathBuf::from(PathIdentity::resolve(&path));
    runtime.next_order = runtime.next_order.saturating_add(1);
    commands.spawn((
        CanonicalStorePath(canonical),
        DocumentQueueOrder(runtime.next_order),
        QueuedDocumentSave::<T> {
            ticket: scope.0.clone(),
            revision,
            spec,
            allow_retired_scope: false,
            marker: PhantomData,
        },
    ));
}

fn track_changes<T>(
    mut docs: Query<(
        &DocumentStoreConfig<T>,
        Ref<T>,
        &mut DocumentStoreState<T>,
        &mut DocumentRuntime<T>,
    )>,
    mut commands: Commands,
) where
    T: Component + Send + Sync + 'static,
{
    let Ok((config, document, mut state, mut runtime)) = docs.single_mut() else {
        return;
    };
    if !config.auto_save_on_change || state.phase != DocumentStorePhase::Ready {
        return;
    }
    let current_tick = Some(document.last_changed());
    if current_tick == runtime.last_seen_tick {
        return;
    }
    runtime.last_seen_tick = current_tick;
    state.dirty = true;
    commands.trigger(Dirty::<DocumentStoreState<T>>::default());
}

fn on_write_request<T>(
    request: On<StoreWriteRequest<DocumentStoreState<T>>>,
    mut docs: Query<(
        &DocumentStoreConfig<T>,
        &T,
        &mut DocumentStoreState<T>,
        &mut DocumentRuntime<T>,
    )>,
    scopes: Query<&StoreScope, Without<DocumentStoreState<T>>>,
    mut saved: MessageWriter<DocumentSaved<T>>,
    mut commands: Commands,
) where
    T: Component + Serialize + Send + Sync + 'static,
{
    let Ok((config, document, mut state, mut runtime)) = docs.single_mut() else {
        return;
    };
    let Ok(scope) = scopes.get(request.entity) else {
        commands.trigger(StoreWriteResult::<DocumentStoreState<T>>::from((
            request.entity,
            request.revision,
            Err(DocumentStoreError::StaleTicket.to_string()),
        )));
        return;
    };
    let spec = match DocumentWriteSpec::try_from((request.path.clone(), config, document)) {
        Ok(spec) => spec,
        Err(err) => {
            state.last_error = Some(err.clone());
            commands.trigger(StoreWriteResult::<DocumentStoreState<T>>::from((
                request.entity,
                request.revision,
                Err(err.to_string()),
            )));
            saved.write(DocumentSaved {
                path: request.path.clone(),
                revision: request.revision,
                skipped: false,
                result: Err(err),
                marker: PhantomData,
            });
            return;
        }
    };
    if request.flush {
        let outcome = DocumentWriteOutcome::try_from(spec);
        state.saving = false;
        let (skipped, result) = match outcome {
            Ok(done) => {
                state.dirty = false;
                state.saved_revision = state.saved_revision.max(request.revision);
                state.last_error = None;
                commands.trigger(StoreWriteResult::<DocumentStoreState<T>>::from((
                    request.entity,
                    request.revision,
                    Ok(()),
                )));
                (done.skipped, Ok(()))
            }
            Err(err) => {
                state.last_error = Some(err.clone());
                commands.trigger(StoreWriteResult::<DocumentStoreState<T>>::from((
                    request.entity,
                    request.revision,
                    Err(err.to_string()),
                )));
                (false, Err(err))
            }
        };
        saved.write(DocumentSaved {
            path: request.path.clone(),
            revision: request.revision,
            skipped,
            result,
            marker: PhantomData,
        });
        return;
    }
    state.saving = true;
    let canonical = PathBuf::from(PathIdentity::resolve(&request.path));
    runtime.next_order = runtime.next_order.saturating_add(1);
    let queued = commands
        .spawn((
            CanonicalStorePath(canonical),
            DocumentQueueOrder(runtime.next_order),
            QueuedDocumentSave::<T> {
                ticket: scope.0.clone(),
                revision: request.revision,
                spec,
                allow_retired_scope: false,
                marker: PhantomData,
            },
        ))
        .id();
    commands.queue(DispatchDocumentSave::<T> {
        entity: queued,
        marker: PhantomData,
    });
}
