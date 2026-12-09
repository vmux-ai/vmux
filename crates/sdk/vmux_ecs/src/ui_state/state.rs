use std::collections::{HashMap, HashSet, VecDeque};
use std::marker::PhantomData;

use bevy_ecs::prelude::{Component, Entity, EntityEvent, Resource, World};
use bevy_ecs::system::Command;
use vmux_api::UiState as UiStateContract;

use crate::ui::UiEmitEvent;

#[derive(Resource)]
pub(super) struct UiStateDirty<S: UiStateContract> {
    pub(super) entities: HashSet<Entity>,
    state: PhantomData<fn() -> S>,
}

impl<S: UiStateContract> Default for UiStateDirty<S> {
    fn default() -> Self {
        Self {
            entities: HashSet::new(),
            state: PhantomData,
        }
    }
}

pub(super) struct UiStateDirtyMut<'a, S: UiStateContract>(pub(super) &'a mut UiStateDirty<S>);

impl<S: UiStateContract> UiStateDirtyMut<'_, S> {
    pub(super) fn mark(&mut self, entity: Entity) {
        self.0.entities.insert(entity);
    }
}

#[derive(Resource)]
pub(super) struct UiStateCache<S: UiStateContract> {
    states: HashMap<String, S>,
    order: VecDeque<String>,
}

impl<S: UiStateContract> Default for UiStateCache<S> {
    fn default() -> Self {
        Self {
            states: HashMap::new(),
            order: VecDeque::new(),
        }
    }
}

impl<S: UiStateContract> UiStateCache<S> {
    const CAPACITY: usize = 8;
}

pub(super) struct UiStateCacheMut<'a, S: UiStateContract>(pub(super) &'a mut UiStateCache<S>);

impl<S: UiStateContract> UiStateCacheMut<'_, S> {
    pub(super) fn key(metadata: &crate::PageMetadata) -> Option<String> {
        if metadata.url.is_empty() {
            return None;
        }
        Some(
            vmux_api::VmuxRoute::canonical(metadata.url.split('#').next().unwrap_or(&metadata.url))
                .unwrap_or_else(|| {
                    metadata
                        .url
                        .split('#')
                        .next()
                        .unwrap_or(&metadata.url)
                        .trim()
                        .to_string()
                }),
        )
    }

    pub(super) fn get(&mut self, key: &str) -> Option<S> {
        let state = self.0.states.get(key)?.clone();
        self.touch(key.to_string());
        Some(state)
    }

    pub(super) fn put(&mut self, key: String, state: S) {
        self.0.states.insert(key.clone(), state);
        self.touch(key);
        while self.0.order.len() > UiStateCache::<S>::CAPACITY {
            if let Some(expired) = self.0.order.pop_front() {
                self.0.states.remove(&expired);
            }
        }
    }

    fn touch(&mut self, key: String) {
        self.0.order.retain(|candidate| candidate != &key);
        self.0.order.push_back(key);
    }
}

#[derive(Component)]
pub struct UiState<S: UiStateContract> {
    pub(super) updates: Vec<S::Update>,
    pub(super) retained: Option<S>,
    pub(super) pending: Option<UiEmitEvent>,
    pub(super) pending_snapshot: bool,
    pub(super) replay: bool,
    pub(super) synced: bool,
    pub(super) navigation_pending: bool,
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
            pending_snapshot: false,
            replay: false,
            synced: false,
            navigation_pending: false,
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
}

pub(super) struct UiStateMut<'a, S: UiStateContract>(pub(super) &'a mut UiState<S>);

impl<S: UiStateContract> UiStateMut<'_, S> {
    pub(super) fn restore(&mut self, state: Option<S>) {
        self.0.updates.clear();
        self.0.retained = state;
        self.0.pending = None;
        self.0.pending_snapshot = false;
        self.0.replay = true;
        self.0.synced = false;
        self.0.navigation_pending = false;
        self.0.authority = None;
        self.0.delivery_attempts = 0;
    }

    pub(super) fn replace(&mut self, key: Option<String>, state: Option<S>) {
        self.0.key = key;
        self.restore(state);
    }

    pub(super) fn bind(&mut self, key: Option<String>, cache: &mut UiStateCache<S>) {
        if self.0.key == key {
            if self.0.retained.is_none()
                && let Some(key) = key.as_deref()
            {
                self.0.retained = UiStateCacheMut(cache).get(key);
            }
            return;
        }
        let previous_key = self.0.key.take();
        let mut navigation_seed = None;
        if let Some(previous_key) = previous_key.as_ref() {
            let pending = std::mem::take(&mut self.0.updates);
            let retained = if pending.is_empty() {
                self.0.retained.take()
            } else {
                Some(S::from_updates(self.0.retained.take(), pending))
            };
            if let Some(mut retained) = retained {
                retained.retain();
                navigation_seed = retained.navigation_seed();
                UiStateCacheMut(cache).put(previous_key.clone(), retained);
            }
        }
        self.0.key = key;
        if previous_key.is_some() || self.0.retained.is_none() {
            self.0.retained = self
                .0
                .key
                .as_deref()
                .and_then(|key| UiStateCacheMut(cache).get(key));
        }
        self.0.navigation_pending = false;
        if self.0.retained.is_none()
            && let Some(seed) = navigation_seed
        {
            self.0.navigation_pending = !seed.navigation_ready();
            self.0.retained = Some(seed);
        }
        self.0.pending = None;
        self.0.pending_snapshot = false;
        self.0.synced = false;
        self.0.authority = None;
        self.0.delivery_attempts = 0;
    }

    pub(super) fn push(
        &mut self,
        key: Option<String>,
        update: S::Update,
        cache: &mut UiStateCache<S>,
    ) {
        self.bind(key, cache);
        self.0.updates.push(update);
        self.0.delivery_attempts = 0;
    }

    fn finish_delivery(&mut self, authority: (u64, u64, u64), delivered: bool) -> bool {
        if self.0.authority != Some(authority) {
            return false;
        }
        if delivered {
            self.0.pending = None;
            if self.0.pending_snapshot {
                self.0.replay = false;
                self.0.synced = true;
            }
            self.0.pending_snapshot = false;
            self.0.delivery_attempts = 0;
            return !self.0.updates.is_empty();
        }
        self.0.delivery_attempts = self.0.delivery_attempts.saturating_add(1);
        self.0.delivery_attempts < 3
    }
}

pub(super) struct UiStateDelivery<S> {
    pub(super) entity: Entity,
    pub(super) authority: (u64, u64, u64),
    pub(super) event: UiEmitEvent,
    pub(super) state: PhantomData<fn() -> S>,
}

impl<S: UiStateContract> Command for UiStateDelivery<S> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let receipt = self.event.receipt.clone();
        world.trigger(self.event);
        world.flush();
        let retry = world
            .get_mut::<UiState<S>>(self.entity)
            .is_some_and(|mut state| {
                UiStateMut(&mut state).finish_delivery(self.authority, receipt.delivered())
            });
        if retry {
            UiStateDirtyMut(&mut world.resource_mut::<UiStateDirty<S>>()).mark(self.entity);
            if let Some(wake) = world.get_resource::<crate::JobWake>() {
                wake.0.wake_by_ref();
            }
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
