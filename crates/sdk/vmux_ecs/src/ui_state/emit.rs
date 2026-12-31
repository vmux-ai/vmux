use std::marker::PhantomData;
use std::mem;

use crate::channel::wire::{
    UiEventPermissions, UiPermissionAllowed, UiState as UiStateContract, UiStateFrame,
};
use bevy_app::{App, Last, Plugin, PostUpdate};
use bevy_ecs::prelude::{
    Commands, DetectChangesMut, Entity, IntoScheduleConfigs, Query, ResMut, Resource, With,
};
use bevy_ecs::schedule::ApplyDeferred;
use rkyv::api::high::HighSerializer;
use rkyv::rancor::Error;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;

use super::state::{CacheStore, UiState, UiStateCache, UiStateDelivery, UiStateStore};
use super::{UiStateEmitSet, UiStateFlushSet};
use crate::ui::{
    UiEmitEvent, UiEmitJsonEvent, UiEmitReceipt, UiIpcBlocked, UiIpcEpoch, UiIpcGeneration,
    UiIpcNavigationRevision, UiIpcReady, UiWireFormat,
};

pub(super) struct UiStateEmitPlugin<S> {
    post_update: bool,
    state: PhantomData<fn() -> S>,
}

impl<S> UiStateEmitPlugin<S> {
    pub(super) fn new(post_update: bool) -> Self {
        Self {
            post_update,
            state: PhantomData,
        }
    }

    fn next_frame(updates: &mut UiState<S>) -> Option<UiStateFrame<S, S::Update>>
    where
        S: UiStateContract,
    {
        let pending = mem::take(&mut updates.updates);
        let send_snapshot = updates.replay || !updates.synced;
        if pending.is_empty() {
            let (true, Some(retained)) = (send_snapshot, updates.retained.as_ref()) else {
                return None;
            };
            if updates.navigation_pending && !retained.navigation_ready() {
                return None;
            }
            (updates.navigation_pending, updates.pending_snapshot) = (false, true);
            return Some(UiStateFrame::Snapshot(retained.clone()));
        }
        if send_snapshot {
            let mut state = S::from_updates(updates.retained.take(), pending);
            if updates.navigation_pending && !state.navigation_ready() {
                state.retain();
                updates.retained = Some(state);
                return None;
            }
            (updates.navigation_pending, updates.pending_snapshot) = (false, true);
            let frame = UiStateFrame::Snapshot(state.clone());
            state.retain();
            updates.retained = Some(state);
            return Some(frame);
        }
        if S::AUTO_DIFF {
            if let Some(retained) = updates.retained.as_mut() {
                let diff = retained.diff_updates(pending)?;
                retained.retain();
                return Some(UiStateFrame::Updates(vec![diff]));
            }
            let mut state = S::from_updates(None, pending);
            (updates.navigation_pending, updates.pending_snapshot) = (false, true);
            let frame = UiStateFrame::Snapshot(state.clone());
            state.retain();
            updates.retained = Some(state);
            return Some(frame);
        }
        let frame = UiStateFrame::Updates(pending.clone());
        let mut state = S::from_updates(updates.retained.take(), pending);
        state.retain();
        updates.retained = Some(state);
        Some(frame)
    }
}

#[derive(Resource)]
struct RegisteredUiStateEmit<S>(PhantomData<fn() -> S>);

#[derive(Resource)]
struct RegisteredUiStatePostUpdate<S>(PhantomData<fn() -> S>);

impl<S> Plugin for UiStateEmitPlugin<S>
where
    S: UiStateContract + serde::Serialize,
    S::Update: serde::Serialize,
    UiStateFrame<S, S::Update>:
        for<'a> rkyv::Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, Error>>,
{
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<RegisteredUiStateEmit<S>>() {
            app.insert_resource(RegisteredUiStateEmit::<S>(PhantomData))
                .add_systems(
                    Last,
                    (prepare::<S>, dispatch::<S>).chain().in_set(UiStateEmitSet),
                );
        }
        if self.post_update
            && !app
                .world()
                .contains_resource::<RegisteredUiStatePostUpdate<S>>()
        {
            app.insert_resource(RegisteredUiStatePostUpdate::<S>(PhantomData))
                .add_systems(
                    PostUpdate,
                    (prepare::<S>, dispatch::<S>, ApplyDeferred)
                        .chain()
                        .in_set(UiStateFlushSet),
                );
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(serde::Serialize)]
struct UiJsonEnvelope<'a, S, U> {
    id: &'a str,
    version: u16,
    #[serde(flatten)]
    frame: &'a UiStateFrame<S, U>,
}

#[derive(bevy_ecs::query::QueryData)]
struct UiStateAuthority {
    generation: &'static UiIpcGeneration,
    navigation_revision: &'static UiIpcNavigationRevision,
    ipc_epoch: &'static UiIpcEpoch,
    metadata: &'static crate::PageMetadata,
    format: Option<&'static UiWireFormat>,
}

fn prepare<S>(
    mut updates: Query<(Entity, &mut UiState<S>)>,
    authority: Query<UiStateAuthority>,
    permissions: Query<&UiEventPermissions>,
    mut cache: ResMut<UiStateCache<S>>,
) where
    S: UiStateContract + serde::Serialize,
    S::Update: serde::Serialize,
    UiStateFrame<S, S::Update>:
        for<'a> rkyv::Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, Error>>,
{
    for (entity, mut updates) in &mut updates {
        if !updates.dirty {
            continue;
        }
        let updates = updates.bypass_change_detection();
        updates.dirty = false;
        let Ok(page_authority) = authority.get(entity) else {
            continue;
        };
        let (generation, navigation_revision, ipc_epoch, metadata, format) = (
            page_authority.generation,
            page_authority.navigation_revision,
            page_authority.ipc_epoch,
            page_authority.metadata,
            page_authority.format,
        );
        UiStateStore::bind(updates, CacheStore::<S>::key(metadata), &mut cache.0);
        if generation.0 == 0
            || navigation_revision.0 == 0
            || ipc_epoch.0 == 0
            || !UiPermissionAllowed::from((
                permissions.iter(),
                metadata.url.as_str(),
                S::PERMISSION,
            ))
            .0
        {
            continue;
        }
        let authority = (generation.0, navigation_revision.0, ipc_epoch.0);
        let wire = format.copied().unwrap_or(UiWireFormat::Binary);
        if updates.authority != Some(authority) || updates.wire != wire {
            (updates.pending, updates.pending_json) = (None, None);
            (updates.pending_snapshot, updates.synced) = (false, false);
            updates.wire = wire;
            updates.replay = updates.retained.is_some();
            updates.authority = Some(authority);
            updates.delivery_attempts = 0;
        }
        if updates.pending.is_some() || updates.pending_json.is_some() {
            updates.pending_delivery = true;
            continue;
        }
        let Some(frame) = UiStateEmitPlugin::<S>::next_frame(updates) else {
            continue;
        };
        match wire {
            UiWireFormat::Binary => {
                updates.pending = Some(UiEmitEvent::from_owned::<S, _>(entity, authority, frame));
            }
            UiWireFormat::Json => {
                let Ok(json) = serde_json::to_string(&UiJsonEnvelope {
                    id: S::id(),
                    version: S::VERSION,
                    frame: &frame,
                }) else {
                    continue;
                };
                updates.pending_json = Some(UiEmitJsonEvent {
                    target: entity,
                    id: S::id(),
                    version: S::VERSION,
                    permission: S::PERMISSION,
                    json,
                    generation: authority.0,
                    navigation_revision: authority.1,
                    ipc_epoch: authority.2,
                    receipt: UiEmitReceipt::default(),
                });
            }
        }
        updates.pending_delivery = updates.pending.is_some() || updates.pending_json.is_some();
    }
}

fn dispatch<S: UiStateContract>(
    mut updates: Query<(Entity, &mut UiState<S>)>,
    ready: Query<(), With<UiIpcReady>>,
    blocked: Query<(), With<UiIpcBlocked>>,
    mut commands: Commands,
) {
    for (entity, mut updates) in &mut updates {
        if !updates.pending_delivery {
            continue;
        }
        let updates = updates.bypass_change_detection();
        updates.pending_delivery = false;
        let Some(authority) = updates.authority else {
            continue;
        };
        if blocked.contains(entity) || !ready.contains(entity) {
            continue;
        }
        if updates.pending.is_some() || updates.pending_json.is_some() {
            commands.queue(UiStateDelivery::<S> {
                entity,
                authority,
                binary: updates.pending.clone(),
                json: updates.pending_json.clone(),
                state: PhantomData,
            });
        }
    }
}
