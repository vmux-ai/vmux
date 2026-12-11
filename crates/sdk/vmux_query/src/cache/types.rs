use std::hash::Hash;
use std::marker::PhantomData;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use crate::{QueryPhase, QueryPolicy};

type ClientEntries<'w, 's, K, V, E> = Query<
    'w,
    's,
    (
        &'static K,
        &'static QueryPhase,
        Option<&'static V>,
        &'static QueryCacheMeta<V, E>,
    ),
>;

#[derive(Component, Debug, PartialEq, Eq)]
pub struct QueryFetchPending<V: Component> {
    pub attempt: u32,
    pub started_at_ms: i64,
    pub marker: PhantomData<fn() -> V>,
}

impl<V: Component> Clone for QueryFetchPending<V> {
    fn clone(&self) -> Self {
        Self {
            attempt: self.attempt,
            started_at_ms: self.started_at_ms,
            marker: PhantomData,
        }
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct QueryCacheMeta<V: Component, E: Clone + Send + Sync + 'static = String> {
    pub error: Option<E>,
    pub fetched_at_ms: Option<i64>,
    pub revision: u64,
    pub marker: PhantomData<fn() -> V>,
}

impl<V: Component, E: Clone + Send + Sync + 'static> Clone for QueryCacheMeta<V, E> {
    fn clone(&self) -> Self {
        Self {
            error: self.error.clone(),
            fetched_at_ms: self.fetched_at_ms,
            revision: self.revision,
            marker: PhantomData,
        }
    }
}

impl<V: Component, E: Clone + Send + Sync + 'static> Default for QueryCacheMeta<V, E> {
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
pub struct QueryCacheSubscription<K: Component + Clone + Eq + Hash, V: Component> {
    pub key: K,
    pub force: bool,
    pub policy: Option<QueryPolicy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> V>,
}

impl<K: Component + Clone + Eq + Hash, V: Component> Clone for QueryCacheSubscription<K, V> {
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

impl<K: Component + Clone + Eq + Hash, V: Component> From<K> for QueryCacheSubscription<K, V> {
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
pub struct QueryCacheFetch<K: Component + Clone + Eq + Hash, V: Component> {
    pub key: K,
    pub force: bool,
    pub managed: bool,
    pub policy: Option<QueryPolicy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> V>,
}

impl<K: Component + Clone + Eq + Hash, V: Component> Clone for QueryCacheFetch<K, V> {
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

impl<K: Component + Clone + Eq + Hash, V: Component> From<K> for QueryCacheFetch<K, V> {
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
pub struct QueryCacheCancel<K: Component + Clone + Eq + Hash, V: Component> {
    pub key: K,
    pub marker: PhantomData<fn() -> V>,
}

impl<K: Component + Clone + Eq + Hash, V: Component> Clone for QueryCacheCancel<K, V> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

impl<K: Component + Clone + Eq + Hash, V: Component> From<K> for QueryCacheCancel<K, V> {
    fn from(key: K) -> Self {
        Self {
            key,
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct QueryCacheInvalidate<K: Component + Clone + Eq + Hash, V: Component> {
    pub key: Option<K>,
    pub refetch_active: bool,
    pub marker: PhantomData<fn() -> V>,
}

impl<K: Component + Clone + Eq + Hash, V: Component> Clone for QueryCacheInvalidate<K, V> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            refetch_active: self.refetch_active,
            marker: PhantomData,
        }
    }
}

impl<K: Component + Clone + Eq + Hash, V: Component> From<Option<K>>
    for QueryCacheInvalidate<K, V>
{
    fn from(key: Option<K>) -> Self {
        Self {
            key,
            refetch_active: true,
            marker: PhantomData,
        }
    }
}

#[derive(SystemParam)]
pub struct QueryCacheClient<
    'w,
    's,
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static = String,
> {
    entries: ClientEntries<'w, 's, K, V, E>,
    fetch_writer: MessageWriter<'w, QueryCacheFetch<K, V>>,
    cancel_writer: MessageWriter<'w, QueryCacheCancel<K, V>>,
    invalidate_writer: MessageWriter<'w, QueryCacheInvalidate<K, V>>,
}

impl<K, V, E> QueryCacheClient<'_, '_, K, V, E>
where
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
{
    pub fn fetch(&mut self, key: K) {
        self.fetch_writer.write(QueryCacheFetch::from(key));
    }

    pub fn force_fetch(&mut self, key: K) {
        self.fetch_writer.write(QueryCacheFetch {
            key,
            force: true,
            managed: false,
            policy: None,
            tags: Vec::new(),
            marker: PhantomData,
        });
    }

    pub fn cancel(&mut self, key: K) {
        self.cancel_writer.write(QueryCacheCancel::from(key));
    }

    pub fn invalidate(&mut self, key: Option<K>) {
        self.invalidate_writer
            .write(QueryCacheInvalidate::from(key));
    }

    pub fn entry(&self, key: &K) -> Option<(QueryPhase, Option<&V>, &QueryCacheMeta<V, E>)> {
        self.entries
            .iter()
            .find(|(entry_key, _, _, _)| *entry_key == key)
            .map(|(_, phase, value, meta)| (*phase, value, meta))
    }

    pub fn data(&self, key: &K) -> Option<&V> {
        self.entry(key).and_then(|(_, value, _)| value)
    }
}
