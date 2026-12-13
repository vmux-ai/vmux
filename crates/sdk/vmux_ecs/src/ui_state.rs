use std::marker::PhantomData;

use bevy_app::{App, Last, Plugin, PostUpdate};
use bevy_ecs::prelude::{
    Add, Commands, DetectChangesMut, Entity, EntityEvent, IntoScheduleConfigs, Mut, On, Query,
    Remove, ResMut, Resource, With, World,
};
use bevy_ecs::schedule::ApplyDeferred;
use bevy_ecs::system::SystemParam;
use rkyv::api::high::HighSerializer;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use vmux_api::{
    UiEventPermissions, UiState as UiStateContract, UiStateFrame, UiStateRegistrar, UiStateSet,
};

pub use bundle::UiPlugin;
pub use state::{UiState, UiStateOps, UiStateWrite, UiStateWriteOps};
use state::{UiStateCache, UiStateDelivery, UiStateDirty, UiStateMut};

use crate::ui::{
    RegisteredUiPermissions, UiIpcBlocked, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision,
    UiIpcPlugin, UiIpcReady, UiPageActivated, UiPageReady, UiWireFormat,
};

mod bundle;
mod state;
#[cfg(test)]
mod tests;

#[crate::phantom_default]
pub struct UiStatePlugin<S> {
    post_update: bool,
    state: PhantomData<fn() -> S>,
}

#[crate::system_set]
pub struct UiStateEmitSet;

#[crate::system_set]
pub struct UiStateFlushSet;

impl<S> UiStatePlugin<S> {
    pub fn with_post_update_flush() -> Self {
        Self {
            post_update: true,
            state: PhantomData,
        }
    }
}

#[derive(Resource)]
struct RegisteredUiStatePostUpdate<S>(PhantomData<fn() -> S>);

impl<S: UiStateSet> Plugin for UiStatePlugin<S> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<UiIpcPlugin>() {
            app.add_plugins(UiIpcPlugin);
        }
        let mut registrar = StateAppRegistrar {
            app,
            post_update: self.post_update,
        };
        S::register_all(&mut registrar);
    }

    fn is_unique(&self) -> bool {
        false
    }
}

struct StateAppRegistrar<'a> {
    app: &'a mut App,
    post_update: bool,
}

impl UiStateRegistrar for StateAppRegistrar<'_> {
    fn register<S>(&mut self)
    where
        S: UiStateContract + serde::Serialize,
        S::Update: serde::Serialize,
        UiStateFrame<S, S::Update>: for<'a> rkyv::Serialize<
                HighSerializer<AlignedVec, ArenaHandle<'a>, rkyv::rancor::Error>,
            >,
    {
        if !self.app.world().contains_resource::<UiStateCache<S>>() {
            self.app
                .init_resource::<UiStateCache<S>>()
                .init_resource::<UiStateDirty<S>>()
                .add_observer(collect::<S>)
                .add_observer(replay::<S>)
                .add_observer(replay_activated::<S>)
                .add_observer(retry_ready::<S>)
                .add_observer(retry_unblocked::<S>)
                .add_observer(retry_permission::<S>)
                .add_observer(cache_removed::<S>)
                .add_systems(Last, emit::<S>.in_set(UiStateEmitSet));
            let permission: &'static [&'static str] = &[S::PERMISSION];
            let mut registered = self
                .app
                .world_mut()
                .get_resource_or_init::<RegisteredUiPermissions>();
            if !registered
                .0
                .iter()
                .any(|slice| slice.contains(&S::PERMISSION))
            {
                registered.0.push(permission);
            }
        }
        if self.post_update
            && !self
                .app
                .world()
                .contains_resource::<RegisteredUiStatePostUpdate<S>>()
        {
            self.app
                .insert_resource(RegisteredUiStatePostUpdate::<S>(PhantomData))
                .add_systems(
                    PostUpdate,
                    (emit::<S>, ApplyDeferred).chain().in_set(UiStateFlushSet),
                );
        }
    }
}

#[derive(SystemParam)]
pub struct UiStateWriter<'w, 's, S: UiStateContract> {
    metadata: Query<'w, 's, &'static crate::PageMetadata>,
    updates: Query<'w, 's, &'static mut UiState<S>>,
    cache: ResMut<'w, UiStateCache<S>>,
    dirty: ResMut<'w, UiStateDirty<S>>,
    commands: Commands<'w, 's>,
}

impl<S: UiStateContract> UiStateWriter<'_, '_, S> {
    pub fn push<T>(&mut self, webview: Entity, update: T)
    where
        T: Into<S::Update>,
    {
        let key = self
            .metadata
            .get(webview)
            .ok()
            .and_then(state::UiStateCacheMut::<S>::key);
        let update = update.into();
        if let Ok(mut updates) = self.updates.get_mut(webview) {
            UiStateMut(&mut updates).push(key, update, &mut self.cache);
            state::UiStateDirtyMut(&mut self.dirty).mark(webview);
            return;
        }
        self.commands.queue(move |world: &mut World| {
            if world.get_entity(webview).is_err() {
                return;
            }
            world.resource_scope(|world, mut cache: Mut<UiStateCache<S>>| {
                if let Some(mut updates) = world.get_mut::<UiState<S>>(webview) {
                    UiStateMut(&mut updates).push(key, update, &mut cache);
                    return;
                }
                let mut updates = UiState::<S>::default();
                UiStateMut(&mut updates).push(key, update, &mut cache);
                world.entity_mut(webview).insert(updates);
            });
            state::UiStateDirtyMut(&mut world.resource_mut::<UiStateDirty<S>>()).mark(webview);
        });
    }

    pub fn sync(&mut self, webview: Entity, state: S) -> bool
    where
        S: UiStateContract<Update = S> + PartialEq,
    {
        let key = self
            .metadata
            .get(webview)
            .ok()
            .and_then(state::UiStateCacheMut::<S>::key);
        if let Ok(existing) = self.updates.get(webview)
            && existing.key == key
            && (existing.updates.last() == Some(&state)
                || (existing.updates.is_empty()
                    && (existing.synced || existing.delivery_attempts < 3)
                    && existing.retained.as_ref() == Some(&state)))
        {
            return false;
        }
        self.push(webview, state);
        true
    }

    pub fn push_if_changed(&mut self, webview: Entity, state: S) -> bool
    where
        S: UiStateContract<Update = S> + PartialEq,
    {
        self.sync(webview, state)
    }

    pub fn sync_all(&mut self, webviews: impl IntoIterator<Item = Entity>, state: &S) -> bool
    where
        S: UiStateContract<Update = S> + PartialEq,
    {
        let mut pushed = false;
        for webview in webviews {
            pushed |= self.sync(webview, state.clone());
        }
        pushed
    }

    pub fn restore(
        &mut self,
        webview: Entity,
        metadata: Option<&crate::PageMetadata>,
        state: Option<S>,
    ) {
        let key = metadata.and_then(state::UiStateCacheMut::<S>::key);
        if let Ok(mut updates) = self.updates.get_mut(webview) {
            UiStateMut(&mut updates).replace(key, state);
            state::UiStateDirtyMut(&mut self.dirty).mark(webview);
            return;
        }
        self.commands.queue(move |world: &mut World| {
            if world.get_entity(webview).is_err() {
                return;
            }
            if let Some(mut updates) = world.get_mut::<UiState<S>>(webview) {
                UiStateMut(&mut updates).replace(key, state);
            } else {
                let mut updates = UiState::<S>::default();
                UiStateMut(&mut updates).replace(key, state);
                world.entity_mut(webview).insert(updates);
            }
            state::UiStateDirtyMut(&mut world.resource_mut::<UiStateDirty<S>>()).mark(webview);
        });
    }
}

fn collect<S: UiStateContract>(trigger: On<UiStateWrite<S>>, mut writer: UiStateWriter<S>) {
    writer.push(trigger.event().webview, trigger.event().update.clone());
}

fn replay<S: UiStateContract>(
    trigger: On<UiPageReady>,
    metadata: Query<&crate::PageMetadata>,
    mut cache: ResMut<UiStateCache<S>>,
    mut dirty: ResMut<UiStateDirty<S>>,
    mut updates: Query<&mut UiState<S>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;

    let key = metadata
        .get(entity)
        .ok()
        .and_then(state::UiStateCacheMut::<S>::key);
    if let Ok(mut updates) = updates.get_mut(entity) {
        UiStateMut(&mut updates).bind(key, &mut cache);
        if !updates.pending_snapshot {
            updates.pending = None;
            updates.pending_json = None;
        }
        updates.replay = true;
        updates.synced = false;
        state::UiStateDirtyMut(&mut dirty).mark(entity);
        return;
    }
    let Some(key) = key else {
        return;
    };
    let Some(state) = state::UiStateCacheMut(&mut cache).get(&key) else {
        return;
    };
    let mut updates = UiState::<S> {
        key: Some(key),
        ..Default::default()
    };
    UiStateMut(&mut updates).restore(Some(state));
    commands.entity(entity).try_insert(updates);
    state::UiStateDirtyMut(&mut dirty).mark(entity);
}

fn replay_activated<S: UiStateContract>(
    trigger: On<UiPageActivated>,
    metadata: Query<&crate::PageMetadata>,
    mut cache: ResMut<UiStateCache<S>>,
    mut dirty: ResMut<UiStateDirty<S>>,
    mut updates: Query<&mut UiState<S>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let key = metadata
        .get(entity)
        .ok()
        .and_then(state::UiStateCacheMut::<S>::key);
    if let Ok(mut updates) = updates.get_mut(entity) {
        UiStateMut(&mut updates).bind(key, &mut cache);
        if !updates.synced {
            updates.replay = true;
            state::UiStateDirtyMut(&mut dirty).mark(entity);
        }
        return;
    }
    let Some(key) = key else {
        return;
    };
    let Some(state) = state::UiStateCacheMut(&mut cache).get(&key) else {
        return;
    };
    let mut updates = UiState::<S> {
        key: Some(key),
        ..Default::default()
    };
    UiStateMut(&mut updates).restore(Some(state));
    commands.entity(entity).try_insert(updates);
    state::UiStateDirtyMut(&mut dirty).mark(entity);
}

fn retry_ready<S: UiStateContract>(
    trigger: On<Add<UiIpcReady>>,
    states: Query<(), With<UiState<S>>>,
    mut dirty: ResMut<UiStateDirty<S>>,
) {
    let entity = trigger.event_target();
    if states.contains(entity) {
        state::UiStateDirtyMut(&mut dirty).mark(entity);
    }
}

fn retry_unblocked<S: UiStateContract>(
    trigger: On<Remove<UiIpcBlocked>>,
    states: Query<(), With<UiState<S>>>,
    mut dirty: ResMut<UiStateDirty<S>>,
) {
    let entity = trigger.event_target();
    if states.contains(entity) {
        state::UiStateDirtyMut(&mut dirty).mark(entity);
    }
}

fn retry_permission<S: UiStateContract>(
    trigger: On<Add<UiEventPermissions>>,
    permissions: Query<&UiEventPermissions>,
    states: Query<(Entity, &crate::PageMetadata), With<UiState<S>>>,
    mut dirty: ResMut<UiStateDirty<S>>,
) {
    let Ok(permission) = permissions.get(trigger.event_target()) else {
        return;
    };
    for (entity, metadata) in &states {
        if vmux_api::page::UiPermissionCheck::allows_page(
            std::iter::once(permission),
            &metadata.url,
            S::PERMISSION,
        ) {
            state::UiStateDirtyMut(&mut dirty).mark(entity);
        }
    }
}

fn cache_removed<S: UiStateContract>(
    trigger: On<Remove<UiState<S>>>,
    mut states: Query<&mut UiState<S>>,
    mut cache: ResMut<UiStateCache<S>>,
) {
    let Ok(mut state) = states.get_mut(trigger.event_target()) else {
        return;
    };
    let Some(key) = state.key.take() else {
        return;
    };
    let pending = std::mem::take(&mut state.updates);
    let retained = if pending.is_empty() {
        state.retained.take()
    } else {
        Some(S::from_updates(state.retained.take(), pending))
    };
    let Some(mut retained) = retained else {
        return;
    };
    retained.retain();
    state::UiStateCacheMut(&mut cache).put(key, retained);
}

#[derive(SystemParam)]
struct UiStateStore<'w, S: UiStateContract> {
    cache: ResMut<'w, UiStateCache<S>>,
    dirty: ResMut<'w, UiStateDirty<S>>,
}

fn emit<S>(
    mut updates: Query<&mut UiState<S>>,
    authority: Query<(
        &UiIpcGeneration,
        &UiIpcNavigationRevision,
        &UiIpcEpoch,
        &crate::PageMetadata,
        Option<&UiWireFormat>,
    )>,
    ready: Query<(), With<UiIpcReady>>,
    blocked: Query<(), With<UiIpcBlocked>>,
    permissions: Query<&UiEventPermissions>,
    mut store: UiStateStore<S>,
    mut commands: Commands,
) where
    S: UiStateContract + serde::Serialize,
    S::Update: serde::Serialize,
    UiStateFrame<S, S::Update>:
        for<'a> rkyv::Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, rkyv::rancor::Error>>,
{
    let entities = std::mem::take(&mut store.dirty.entities);
    for entity in entities {
        let Ok(mut updates) = updates.get_mut(entity) else {
            continue;
        };
        let Ok((generation, navigation_revision, ipc_epoch, metadata, format)) =
            authority.get(entity)
        else {
            continue;
        };
        let updates = updates.bypass_change_detection();
        UiStateMut(updates).bind(state::UiStateCacheMut::<S>::key(metadata), &mut store.cache);
        if generation.0 == 0
            || navigation_revision.0 == 0
            || ipc_epoch.0 == 0
            || !vmux_api::page::UiPermissionCheck::allows_page(
                permissions.iter(),
                &metadata.url,
                S::PERMISSION,
            )
        {
            continue;
        }
        let authority = (generation.0, navigation_revision.0, ipc_epoch.0);
        let wire = format.copied().unwrap_or(UiWireFormat::Binary);
        state::UiStateEncoder(updates).prepare(entity, authority, wire);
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
