use std::hash::Hash;
use std::marker::PhantomData;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_job::Lane;

use crate::{QueryPhase, QueryPolicy};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfinitePageOutput<P, C> {
    pub page: P,
    pub next_cursor: Option<C>,
    pub prev_cursor: Option<C>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InfinitePageDirection {
    #[default]
    Initial,
    Next,
    Previous,
}

#[derive(Component)]
pub(super) struct PendingInfiniteFetch<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
> {
    pub(super) key: K,
    pub(super) cursor: Option<C>,
    pub(super) lane: Lane,
    pub(super) marker: PhantomData<fn() -> Q>,
}

#[derive(Component)]
pub(super) struct InfiniteTaskOutcome<
    Q: Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
> {
    pub(super) result: Result<InfinitePageOutput<P, C>, E>,
    pub(super) marker: PhantomData<fn() -> Q>,
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct InfiniteQueryKey<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static>
{
    pub key: K,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for InfiniteQueryKey<Q, K>
{
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct InfinitePages<
    Q: Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static = String,
> {
    pub pages: Vec<P>,
    pub next_cursor: Option<C>,
    pub prev_cursor: Option<C>,
    pub has_next: bool,
    pub has_prev: bool,
    pub error: Option<E>,
    pub fetched_at_ms: Option<i64>,
    pub revision: u64,
    pub marker: PhantomData<fn() -> Q>,
}

impl<
    Q: Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
> Clone for InfinitePages<Q, P, C, E>
{
    fn clone(&self) -> Self {
        Self {
            pages: self.pages.clone(),
            next_cursor: self.next_cursor.clone(),
            prev_cursor: self.prev_cursor.clone(),
            has_next: self.has_next,
            has_prev: self.has_prev,
            error: self.error.clone(),
            fetched_at_ms: self.fetched_at_ms,
            revision: self.revision,
            marker: PhantomData,
        }
    }
}

impl<
    Q: Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
> Default for InfinitePages<Q, P, C, E>
{
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            next_cursor: None,
            prev_cursor: None,
            has_next: false,
            has_prev: false,
            error: None,
            fetched_at_ms: None,
            revision: 0,
            marker: PhantomData,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct InfiniteInFlight {
    pub job: Entity,
    pub direction: InfinitePageDirection,
    pub started_at_ms: i64,
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct InfiniteQuerySubscription<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
> {
    pub key: K,
    pub force: bool,
    pub policy: Option<QueryPolicy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for InfiniteQuerySubscription<Q, K>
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
    for InfiniteQuerySubscription<Q, K>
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
    for InfiniteQuerySubscription<Q, K>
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
pub struct InfiniteFetchRequest<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
> {
    pub key: K,
    pub force: bool,
    pub managed: bool,
    pub policy: Option<QueryPolicy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for InfiniteFetchRequest<Q, K>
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
    for InfiniteFetchRequest<Q, K>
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
pub struct FetchNextPage<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> {
    pub key: K,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for FetchNextPage<Q, K>
{
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> From<K>
    for FetchNextPage<Q, K>
{
    fn from(key: K) -> Self {
        Self {
            key,
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct FetchPreviousPage<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static>
{
    pub key: K,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for FetchPreviousPage<Q, K>
{
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> From<K>
    for FetchPreviousPage<Q, K>
{
    fn from(key: K) -> Self {
        Self {
            key,
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct InfiniteInvalidate<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
> {
    pub key: Option<K>,
    pub refetch_active: bool,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for InfiniteInvalidate<Q, K>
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
    for InfiniteInvalidate<Q, K>
{
    fn from(key: Option<K>) -> Self {
        Self {
            key,
            refetch_active: true,
            marker: PhantomData,
        }
    }
}

type InfiniteClientEntries<'w, 's, Q, K, C, P, E> = Query<
    'w,
    's,
    (
        &'static InfiniteQueryKey<Q, K>,
        &'static QueryPhase,
        &'static InfinitePages<Q, P, C, E>,
    ),
>;

pub type InfinitePagesView<'a, Q, P, C, E = String> = (QueryPhase, &'a InfinitePages<Q, P, C, E>);

#[derive(SystemParam)]
pub struct InfiniteQueryClient<
    'w,
    's,
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static = String,
> {
    entries: InfiniteClientEntries<'w, 's, Q, K, C, P, E>,
    fetch_writer: MessageWriter<'w, InfiniteFetchRequest<Q, K>>,
    next_writer: MessageWriter<'w, FetchNextPage<Q, K>>,
    prev_writer: MessageWriter<'w, FetchPreviousPage<Q, K>>,
    invalidate_writer: MessageWriter<'w, InfiniteInvalidate<Q, K>>,
}

impl<Q, K, C, P, E> InfiniteQueryClient<'_, '_, Q, K, C, P, E>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    pub fn fetch(&mut self, key: K) {
        self.fetch_writer.write(InfiniteFetchRequest::from(key));
    }

    pub fn fetch_next(&mut self, key: K) {
        self.next_writer.write(FetchNextPage::from(key));
    }

    pub fn fetch_previous(&mut self, key: K) {
        self.prev_writer.write(FetchPreviousPage::from(key));
    }

    pub fn invalidate(&mut self, key: Option<K>) {
        self.invalidate_writer.write(InfiniteInvalidate::from(key));
    }

    pub fn pages(&self, key: &K) -> Option<InfinitePagesView<'_, Q, P, C, E>> {
        self.entries
            .iter()
            .find(|(entry_key, _, _)| &entry_key.key == key)
            .map(|(_, phase, pages)| (*phase, pages))
    }
}
