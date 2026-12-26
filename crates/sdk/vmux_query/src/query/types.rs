use std::hash::Hash;
use std::marker::PhantomData;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_job::Lane;

use crate::{QueryPhase, QueryPolicy};

#[derive(Component)]
pub(super) struct PendingQueryFetch<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
> {
    pub(super) key: K,
    pub(super) lane: Lane,
    pub(super) marker: PhantomData<fn() -> Q>,
}

#[derive(Component)]
pub(super) struct QueryTaskOutcome<
    Q: Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
> {
    pub(super) result: Result<V, E>,
    pub(super) marker: PhantomData<fn() -> Q>,
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct QueryKey<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> {
    pub key: K,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for QueryKey<Q, K>
{
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> From<K>
    for QueryKey<Q, K>
{
    fn from(key: K) -> Self {
        Self {
            key,
            marker: PhantomData,
        }
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct QuerySnapshot<
    Q: Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static = String,
> {
    pub data: Option<V>,
    pub error: Option<E>,
    pub fetched_at_ms: Option<i64>,
    pub revision: u64,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, V: Clone + Send + Sync + 'static, E: Clone + Send + Sync + 'static>
    Clone for QuerySnapshot<Q, V, E>
{
    fn clone(&self) -> Self {
        Self {
            data: self.data.clone(),
            error: self.error.clone(),
            fetched_at_ms: self.fetched_at_ms,
            revision: self.revision,
            marker: PhantomData,
        }
    }
}

impl<Q: Send + Sync + 'static, V: Clone + Send + Sync + 'static, E: Clone + Send + Sync + 'static>
    Default for QuerySnapshot<Q, V, E>
{
    fn default() -> Self {
        Self {
            data: None,
            error: None,
            fetched_at_ms: None,
            revision: 0,
            marker: PhantomData,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryInFlight {
    pub job: Entity,
    pub attempt: u32,
    pub started_at_ms: i64,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryRetryAt {
    pub retry_at_ms: i64,
    pub attempt: u32,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryGcDeadline {
    pub expires_at_ms: i64,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QuerySubscriptionManaged;

#[derive(Component, Debug, PartialEq, Eq)]
pub struct QuerySubscription<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static>
{
    pub key: K,
    pub force: bool,
    pub policy: Option<QueryPolicy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for QuerySubscription<Q, K>
{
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

impl<Q: Send + Sync + 'static, K: Clone + Default + Eq + Hash + Send + Sync + 'static> Default
    for QuerySubscription<Q, K>
{
    fn default() -> Self {
        Self {
            key: K::default(),
            force: false,
            policy: None,
            tags: Vec::new(),
            marker: PhantomData,
        }
    }
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> From<K>
    for QuerySubscription<Q, K>
{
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
pub struct QueryFetchRequest<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static>
{
    pub key: K,
    pub force: bool,
    pub managed: bool,
    pub policy: Option<QueryPolicy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for QueryFetchRequest<Q, K>
{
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

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> From<K>
    for QueryFetchRequest<Q, K>
{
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
pub struct QueryCancelRequest<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
> {
    pub key: K,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for QueryCancelRequest<Q, K>
{
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> From<K>
    for QueryCancelRequest<Q, K>
{
    fn from(key: K) -> Self {
        Self {
            key,
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct QueryInvalidate<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> {
    pub key: Option<K>,
    pub refetch_active: bool,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for QueryInvalidate<Q, K>
{
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            refetch_active: self.refetch_active,
            marker: PhantomData,
        }
    }
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> From<Option<K>>
    for QueryInvalidate<Q, K>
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
pub struct QueryClient<
    'w,
    's,
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static = String,
> {
    entries: Query<
        'w,
        's,
        (
            &'static QueryKey<Q, K>,
            &'static QueryPhase,
            &'static QuerySnapshot<Q, V, E>,
        ),
    >,
    fetch_writer: MessageWriter<'w, QueryFetchRequest<Q, K>>,
    cancel_writer: MessageWriter<'w, QueryCancelRequest<Q, K>>,
    invalidate_writer: MessageWriter<'w, QueryInvalidate<Q, K>>,
}

impl<Q, K, V, E> QueryClient<'_, '_, Q, K, V, E>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    pub fn fetch(&mut self, key: K) {
        self.fetch_writer.write(QueryFetchRequest::from(key));
    }

    pub fn force_fetch(&mut self, key: K) {
        self.fetch_writer.write(QueryFetchRequest {
            key,
            force: true,
            managed: false,
            policy: None,
            tags: Vec::new(),
            marker: PhantomData,
        });
    }

    pub fn cancel(&mut self, key: K) {
        self.cancel_writer.write(QueryCancelRequest::from(key));
    }

    pub fn invalidate(&mut self, key: Option<K>) {
        self.invalidate_writer.write(QueryInvalidate::from(key));
    }

    pub fn snapshot(&self, key: &K) -> Option<(QueryPhase, &QuerySnapshot<Q, V, E>)> {
        self.entries
            .iter()
            .find(|(entry_key, _, _)| &entry_key.key == key)
            .map(|(_, phase, snapshot)| (*phase, snapshot))
    }

    pub fn data(&self, key: &K) -> Option<&V> {
        self.snapshot(key)
            .and_then(|(_, snapshot)| snapshot.data.as_ref())
    }
}
