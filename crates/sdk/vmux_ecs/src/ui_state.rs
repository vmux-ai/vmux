use std::marker::PhantomData;
use std::mem;

use crate::channel::wire::{
    UiEventPermissions, UiPermissionAllowed, UiState as UiStateContract, UiStateFrame,
    UiStateRegistrar, UiStateSet,
};
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{
    Add, Commands, Component, Entity, EntityEvent, Mut, On, Query, Remove, ResMut, World,
};
use bevy_ecs::system::{Command, SystemParam};
use rkyv::api::high::HighSerializer;
use rkyv::rancor::Error;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;

pub use bundle::UiPlugin;
use emit::UiStateEmitPlugin;
pub use map::UiStateMapPlugin;
use state::{CacheStore, UiStateCache, UiStateStore};
pub use state::{UiState, UiStateWrite};

use crate::ui::{
    RegisteredUiPermissions, UiIpcBlocked, UiIpcPlugin, UiIpcReady, UiPageActivated, UiPageReady,
};

mod bundle;
mod emit;
mod map;
mod state;
mod sync;
#[cfg(test)]
mod tests;

#[crate::phantom_default]
pub struct UiStatePlugin<S> {
    post_update: bool,
    sync_component: Option<fn(&mut App)>,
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
            sync_component: None,
            state: PhantomData,
        }
    }

    pub fn from_component() -> Self
    where
        S: Component + UiStateContract + UiStateSet + PartialEq + Into<S::Update>,
    {
        Self {
            post_update: false,
            sync_component: Some(Self::install_component_sync),
            state: PhantomData,
        }
    }

    fn install_component_sync(app: &mut App)
    where
        S: Component + UiStateContract + PartialEq + Into<S::Update>,
    {
        app.add_plugins(sync::UiStateComponentSyncPlugin::<S>::default());
    }
}

impl<S: UiStateSet> Plugin for UiStatePlugin<S> {
    fn build(&self, app: &mut App) {
        let mut registrar = StateAppRegistrar {
            app,
            post_update: self.post_update,
        };
        S::register_all(&mut registrar);
        if let Some(register_sync) = self.sync_component {
            register_sync(app);
        }
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<UiIpcPlugin>(),
            "UiStatePlugin requires vmux_ecs::UiIpcPlugin"
        );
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
        UiStateFrame<S, S::Update>:
            for<'a> rkyv::Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, Error>>,
    {
        if !self.app.world().contains_resource::<UiStateCache<S>>() {
            self.app
                .init_resource::<UiStateCache<S>>()
                .add_observer(collect::<S>)
                .add_observer(replay::<S>)
                .add_observer(replay_activated::<S>)
                .add_observer(retry_ready::<S>)
                .add_observer(retry_unblocked::<S>)
                .add_observer(retry_permission::<S>)
                .add_observer(cache_removed::<S>);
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
        self.app
            .add_plugins(UiStateEmitPlugin::<S>::new(self.post_update));
    }
}

#[derive(SystemParam)]
pub struct UiStateWriter<'w, 's, S: UiStateContract> {
    metadata: Query<'w, 's, &'static crate::PageMetadata>,
    updates: Query<'w, 's, &'static mut UiState<S>>,
    cache: ResMut<'w, UiStateCache<S>>,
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
            .and_then(CacheStore::<S>::key);
        let update = update.into();
        if let Ok(mut updates) = self.updates.get_mut(webview) {
            UiStateStore::push(&mut updates, key, update, &mut self.cache.0);
            updates.dirty = true;
            return;
        }
        self.commands.queue(UiStatePushCommand::<S> {
            webview,
            key,
            update,
        });
    }

    pub fn sync(&mut self, webview: Entity, state: S) -> bool
    where
        S: UiStateContract + PartialEq + Into<S::Update>,
    {
        let key = self
            .metadata
            .get(webview)
            .ok()
            .and_then(CacheStore::<S>::key);
        if let Ok(existing) = self.updates.get(webview)
            && existing.key == key
        {
            if existing.updates.is_empty() {
                if S::AUTO_DIFF
                    && existing.synced
                    && let Some(prev) = existing.retained.as_ref()
                {
                    let Some(diff) = state.diff_from(prev) else {
                        return false;
                    };
                    self.push(webview, diff);
                    return true;
                }
                if (existing.synced || existing.delivery_attempts < 3)
                    && existing.retained.as_ref() == Some(&state)
                {
                    return false;
                }
            } else if S::from_updates(existing.retained.clone(), existing.updates.clone()) == state
            {
                return false;
            }
        }
        self.push(webview, state);
        true
    }

    pub fn push_if_changed(&mut self, webview: Entity, state: S) -> bool
    where
        S: UiStateContract + PartialEq + Into<S::Update>,
    {
        self.sync(webview, state)
    }

    pub fn sync_all(&mut self, webviews: impl IntoIterator<Item = Entity>, state: &S) -> bool
    where
        S: UiStateContract + PartialEq + Into<S::Update>,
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
        let key = metadata.and_then(CacheStore::<S>::key);
        if let Ok(mut updates) = self.updates.get_mut(webview) {
            UiStateStore::replace(&mut updates, key, state);
            updates.dirty = true;
            return;
        }
        self.commands.queue(UiStateRestoreCommand::<S> {
            webview,
            key,
            state,
        });
    }
}

struct UiStatePushCommand<S: UiStateContract> {
    webview: Entity,
    key: Option<String>,
    update: S::Update,
}

impl<S: UiStateContract> Command for UiStatePushCommand<S> {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.get_entity(self.webview).is_err() {
            return;
        }
        world.resource_scope(|world, mut cache: Mut<UiStateCache<S>>| {
            if let Some(mut updates) = world.get_mut::<UiState<S>>(self.webview) {
                UiStateStore::push(&mut updates, self.key, self.update, &mut cache.0);
                updates.dirty = true;
                return;
            }
            let mut updates = UiState::<S> {
                dirty: true,
                ..Default::default()
            };
            UiStateStore::push(&mut updates, self.key, self.update, &mut cache.0);
            world.entity_mut(self.webview).insert(updates);
        });
    }
}

struct UiStateRestoreCommand<S: UiStateContract> {
    webview: Entity,
    key: Option<String>,
    state: Option<S>,
}

impl<S: UiStateContract> Command for UiStateRestoreCommand<S> {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.get_entity(self.webview).is_err() {
            return;
        }
        if let Some(mut updates) = world.get_mut::<UiState<S>>(self.webview) {
            UiStateStore::replace(&mut updates, self.key, self.state);
            updates.dirty = true;
        } else {
            let mut updates = UiState::<S> {
                dirty: true,
                ..Default::default()
            };
            UiStateStore::replace(&mut updates, self.key, self.state);
            world.entity_mut(self.webview).insert(updates);
        }
    }
}

fn collect<S: UiStateContract>(trigger: On<UiStateWrite<S>>, mut writer: UiStateWriter<S>) {
    writer.push(trigger.event().webview, trigger.event().update.clone());
}

fn replay<S: UiStateContract>(
    trigger: On<UiPageReady>,
    mut store: UiStateStore<S>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let key = store
        .metadata
        .get(entity)
        .ok()
        .and_then(CacheStore::<S>::key);
    if let Ok(mut updates) = store.updates.get_mut(entity) {
        UiStateStore::bind(&mut updates, key, &mut store.cache.0);
        if !updates.pending_snapshot {
            updates.pending = None;
            updates.pending_json = None;
        }
        updates.replay = true;
        updates.synced = false;
        updates.dirty = true;
        return;
    }
    let Some(key) = key else {
        return;
    };
    let Some(state) = store.cache.0.get(&key) else {
        return;
    };
    let mut updates = UiState::<S> {
        key: Some(key),
        dirty: true,
        ..Default::default()
    };
    UiStateStore::restore(&mut updates, Some(state));
    commands.entity(entity).try_insert(updates);
}

fn replay_activated<S: UiStateContract>(
    trigger: On<UiPageActivated>,
    mut store: UiStateStore<S>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let key = store
        .metadata
        .get(entity)
        .ok()
        .and_then(CacheStore::<S>::key);
    if let Ok(mut updates) = store.updates.get_mut(entity) {
        UiStateStore::bind(&mut updates, key, &mut store.cache.0);
        if !updates.synced {
            updates.replay = true;
            updates.dirty = true;
        }
        return;
    }
    let Some(key) = key else {
        return;
    };
    let Some(state) = store.cache.0.get(&key) else {
        return;
    };
    let mut updates = UiState::<S> {
        key: Some(key),
        dirty: true,
        ..Default::default()
    };
    UiStateStore::restore(&mut updates, Some(state));
    commands.entity(entity).try_insert(updates);
}

fn retry_ready<S: UiStateContract>(
    trigger: On<Add<UiIpcReady>>,
    mut states: Query<&mut UiState<S>>,
) {
    if let Ok(mut state) = states.get_mut(trigger.event_target()) {
        state.dirty = true;
    }
}

fn retry_unblocked<S: UiStateContract>(
    trigger: On<Remove<UiIpcBlocked>>,
    mut states: Query<&mut UiState<S>>,
) {
    if let Ok(mut state) = states.get_mut(trigger.event_target()) {
        state.dirty = true;
    }
}

fn retry_permission<S: UiStateContract>(
    trigger: On<Add<UiEventPermissions>>,
    permissions: Query<&UiEventPermissions>,
    mut states: Query<(&mut UiState<S>, &crate::PageMetadata)>,
) {
    let Ok(permission) = permissions.get(trigger.event_target()) else {
        return;
    };
    for (mut state, metadata) in &mut states {
        if UiPermissionAllowed::from((permission, metadata.url.as_str(), S::PERMISSION)).0 {
            state.dirty = true;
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
    let pending = mem::take(&mut state.updates);
    let retained = if pending.is_empty() {
        state.retained.take()
    } else {
        Some(S::from_updates(state.retained.take(), pending))
    };
    let Some(mut retained) = retained else {
        return;
    };
    retained.retain();
    cache.0.put(key, retained);
}
