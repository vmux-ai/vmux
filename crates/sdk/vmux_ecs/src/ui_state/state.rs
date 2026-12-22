use std::collections::{HashMap, VecDeque};
use std::marker::PhantomData;

use bevy_ecs::prelude::{Component, Entity, EntityEvent, Query, ResMut, Resource, World};
use bevy_ecs::system::{Command, SystemParam};
use vmux_api::UiState as UiStateContract;

use crate::ui::{UiEmitEvent, UiEmitJsonEvent, UiWireFormat};

pub(super) struct CacheStore<S> {
    states: HashMap<String, S>,
    order: VecDeque<String>,
}

impl<S> Default for CacheStore<S> {
    fn default() -> Self {
        Self {
            states: HashMap::new(),
            order: VecDeque::new(),
        }
    }
}

impl<S: UiStateContract> CacheStore<S> {
    const CAPACITY: usize = 8;

    pub(super) fn key(metadata: &crate::PageMetadata) -> Option<String> {
        if metadata.url.is_empty() {
            return None;
        }
        let base = metadata.url.split('#').next().unwrap_or(&metadata.url);
        Some(vmux_api::VmuxRoute::canonical(base).unwrap_or_else(|| base.trim().to_string()))
    }

    pub(super) fn get(&mut self, key: &str) -> Option<S> {
        let state = self.states.get(key)?.clone();
        self.touch(key.to_string());
        Some(state)
    }

    pub(super) fn put(&mut self, key: String, state: S) {
        self.states.insert(key.clone(), state);
        self.touch(key);
        while self.order.len() > Self::CAPACITY {
            if let Some(expired) = self.order.pop_front() {
                self.states.remove(&expired);
            }
        }
    }

    fn touch(&mut self, key: String) {
        self.order.retain(|candidate| candidate != &key);
        self.order.push_back(key);
    }
}

#[derive(Resource)]
pub(super) struct UiStateCache<S: UiStateContract>(pub(super) CacheStore<S>);

impl<S: UiStateContract> Default for UiStateCache<S> {
    fn default() -> Self {
        Self(CacheStore::default())
    }
}

#[derive(Component)]
pub struct UiState<S: UiStateContract> {
    pub(super) updates: Vec<S::Update>,
    pub(super) retained: Option<S>,
    pub(super) pending: Option<UiEmitEvent>,
    pub(super) pending_json: Option<UiEmitJsonEvent>,
    pub(super) pending_snapshot: bool,
    pub(super) pending_delivery: bool,
    pub(super) wire: UiWireFormat,
    pub(super) replay: bool,
    pub(super) synced: bool,
    pub(super) navigation_pending: bool,
    pub(super) dirty: bool,
    pub(super) key: Option<String>,
    pub(super) authority: Option<(u64, u64, u64)>,
    pub(super) delivery_attempts: u8,
    pub(super) state: PhantomData<fn() -> S>,
}

impl<S: UiStateContract> Default for UiState<S> {
    fn default() -> Self {
        Self {
            updates: Vec::new(),
            retained: None,
            pending: None,
            pending_json: None,
            pending_snapshot: false,
            pending_delivery: false,
            wire: UiWireFormat::Binary,
            replay: false,
            synced: false,
            navigation_pending: false,
            dirty: false,
            key: None,
            authority: None,
            delivery_attempts: 0,
            state: PhantomData,
        }
    }
}

pub struct UiStateOps<'a, S: UiStateContract>(pub &'a UiState<S>);

impl<'a, S: UiStateContract> UiStateOps<'a, S> {
    pub fn current(self) -> Option<&'a S> {
        self.0.retained.as_ref()
    }

    pub fn pending_updates(self) -> &'a [S::Update] {
        &self.0.updates
    }
}

#[derive(SystemParam)]
pub(super) struct UiStateStore<'w, 's, S: UiStateContract> {
    pub(super) metadata: Query<'w, 's, &'static crate::PageMetadata>,
    pub(super) updates: Query<'w, 's, &'static mut UiState<S>>,
    pub(super) cache: ResMut<'w, UiStateCache<S>>,
}

impl<S: UiStateContract> UiStateStore<'_, '_, S> {
    pub(super) fn restore(target: &mut UiState<S>, state: Option<S>) {
        target.updates.clear();
        target.retained = state;
        target.pending = None;
        target.pending_json = None;
        target.pending_snapshot = false;
        target.pending_delivery = false;
        target.replay = true;
        target.synced = false;
        target.navigation_pending = false;
        target.authority = None;
        target.delivery_attempts = 0;
    }

    pub(super) fn replace(target: &mut UiState<S>, key: Option<String>, state: Option<S>) {
        target.key = key;
        Self::restore(target, state);
    }

    pub(super) fn bind(target: &mut UiState<S>, key: Option<String>, cache: &mut CacheStore<S>) {
        if target.key == key {
            if target.retained.is_none()
                && let Some(key) = key.as_deref()
            {
                target.retained = cache.get(key);
            }
            return;
        }
        let previous_key = target.key.take();
        let mut navigation_seed = None;
        if let Some(previous_key) = previous_key.as_ref() {
            let pending = std::mem::take(&mut target.updates);
            let retained = if pending.is_empty() {
                target.retained.take()
            } else {
                Some(S::from_updates(target.retained.take(), pending))
            };
            if let Some(mut retained) = retained {
                retained.retain();
                navigation_seed = retained.navigation_seed();
                cache.put(previous_key.clone(), retained);
            }
        }
        target.key = key;
        if previous_key.is_some() || target.retained.is_none() {
            target.retained = target.key.as_deref().and_then(|key| cache.get(key));
        }
        target.navigation_pending = false;
        if target.retained.is_none()
            && let Some(seed) = navigation_seed
        {
            target.navigation_pending = !seed.navigation_ready();
            target.retained = Some(seed);
        }
        target.pending = None;
        target.pending_json = None;
        target.pending_snapshot = false;
        target.pending_delivery = false;
        target.synced = false;
        target.authority = None;
        target.delivery_attempts = 0;
    }

    pub(super) fn push(
        target: &mut UiState<S>,
        key: Option<String>,
        update: S::Update,
        cache: &mut CacheStore<S>,
    ) {
        Self::bind(target, key, cache);
        target.updates.push(update);
        target.delivery_attempts = 0;
    }
}

pub(super) struct UiStateDelivery<S> {
    pub(super) entity: Entity,
    pub(super) authority: (u64, u64, u64),
    pub(super) binary: Option<UiEmitEvent>,
    pub(super) json: Option<UiEmitJsonEvent>,
    pub(super) state: PhantomData<fn() -> S>,
}

impl<S: UiStateContract> Command for UiStateDelivery<S> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let receipt = if let Some(event) = self.binary {
            let receipt = event.receipt.clone();
            world.trigger(event);
            receipt
        } else if let Some(event) = self.json {
            let receipt = event.receipt.clone();
            world.trigger(event);
            receipt
        } else {
            return;
        };
        world.flush();
        let retry = world
            .get_mut::<UiState<S>>(self.entity)
            .is_some_and(|mut state| {
                if state.authority != Some(self.authority) {
                    return false;
                }
                let retry = if receipt.delivered() {
                    state.pending = None;
                    state.pending_json = None;
                    if state.pending_snapshot {
                        state.replay = false;
                        state.synced = true;
                    }
                    state.pending_snapshot = false;
                    state.delivery_attempts = 0;
                    !state.updates.is_empty()
                } else {
                    state.delivery_attempts = state.delivery_attempts.saturating_add(1);
                    state.delivery_attempts < 3
                };
                if retry {
                    state.dirty = true;
                }
                retry
            });
        if retry && let Some(wake) = world.get_resource::<crate::JobWake>() {
            wake.0.wake_by_ref();
        }
    }
}

#[derive(Clone, EntityEvent)]
pub struct UiStateWrite<S: UiStateContract> {
    #[event_target]
    pub(super) webview: Entity,
    pub(super) update: S::Update,
}

impl<S: UiStateContract> UiStateWrite<S> {
    pub fn from_event<T>(webview: Entity, event: &T) -> Self
    where
        T: Clone + Into<S::Update>,
    {
        Self {
            webview,
            update: event.clone().into(),
        }
    }
}

pub struct UiStateWriteOps<'a, S: UiStateContract>(pub &'a UiStateWrite<S>);

impl<'a, S: UiStateContract> UiStateWriteOps<'a, S> {
    pub fn webview(self) -> Entity {
        self.0.webview
    }

    pub fn update(self) -> &'a S::Update {
        &self.0.update
    }
}
