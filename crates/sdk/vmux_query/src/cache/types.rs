use std::hash::Hash;
use std::marker::PhantomData;

use bevy_ecs::prelude::*;

use crate::Policy;

#[derive(Component, Debug, PartialEq, Eq)]
pub struct FetchPending<V: Component> {
    pub attempt: u32,
    pub started_at_ms: i64,
    pub marker: PhantomData<fn() -> V>,
}

impl<V: Component> Clone for FetchPending<V> {
    fn clone(&self) -> Self {
        Self {
            attempt: self.attempt,
            started_at_ms: self.started_at_ms,
            marker: PhantomData,
        }
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct CacheMeta<V: Component, E: Clone + Send + Sync + 'static = String> {
    pub error: Option<E>,
    pub fetched_at_ms: Option<i64>,
    pub revision: u64,
    pub marker: PhantomData<fn() -> V>,
}

impl<V: Component, E: Clone + Send + Sync + 'static> Clone for CacheMeta<V, E> {
    fn clone(&self) -> Self {
        Self {
            error: self.error.clone(),
            fetched_at_ms: self.fetched_at_ms,
            revision: self.revision,
            marker: PhantomData,
        }
    }
}

impl<V: Component, E: Clone + Send + Sync + 'static> Default for CacheMeta<V, E> {
    fn default() -> Self {
        Self {
            error: None,
            fetched_at_ms: None,
            revision: 0,
            marker: PhantomData,
        }
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct CacheSubscription<K: Component + Clone + Eq + Hash, V: Component> {
    pub key: K,
    pub force: bool,
    pub policy: Option<Policy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> V>,
}

impl<K: Component + Clone + Eq + Hash, V: Component> Clone for CacheSubscription<K, V> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            force: self.force,
            policy: self.policy,
            tags: self.tags.clone(),
            marker: PhantomData,
        }
    }
}

impl<K: Component + Clone + Eq + Hash, V: Component> From<K> for CacheSubscription<K, V> {
    fn from(key: K) -> Self {
        Self {
            key,
            force: false,
            policy: None,
            tags: Vec::new(),
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct CacheFetch<K: Component + Clone + Eq + Hash, V: Component> {
    pub key: K,
    pub force: bool,
    pub managed: bool,
    pub policy: Option<Policy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> V>,
}

impl<K: Component + Clone + Eq + Hash, V: Component> Clone for CacheFetch<K, V> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            force: self.force,
            managed: self.managed,
            policy: self.policy,
            tags: self.tags.clone(),
            marker: PhantomData,
        }
    }
}

impl<K: Component + Clone + Eq + Hash, V: Component> From<K> for CacheFetch<K, V> {
    fn from(key: K) -> Self {
        Self {
            key,
            force: false,
            managed: false,
            policy: None,
            tags: Vec::new(),
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct CacheCancel<K: Component + Clone + Eq + Hash, V: Component> {
    pub key: K,
    pub marker: PhantomData<fn() -> V>,
}

impl<K: Component + Clone + Eq + Hash, V: Component> Clone for CacheCancel<K, V> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

impl<K: Component + Clone + Eq + Hash, V: Component> From<K> for CacheCancel<K, V> {
    fn from(key: K) -> Self {
        Self {
            key,
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct CacheInvalidate<K: Component + Clone + Eq + Hash, V: Component> {
    pub key: Option<K>,
    pub refetch_active: bool,
    pub marker: PhantomData<fn() -> V>,
}

impl<K: Component + Clone + Eq + Hash, V: Component> Clone for CacheInvalidate<K, V> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            refetch_active: self.refetch_active,
            marker: PhantomData,
        }
    }
}

impl<K: Component + Clone + Eq + Hash, V: Component> From<Option<K>> for CacheInvalidate<K, V> {
    fn from(key: Option<K>) -> Self {
        Self {
            key,
            refetch_active: true,
            marker: PhantomData,
        }
    }
}
