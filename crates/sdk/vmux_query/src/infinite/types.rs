use std::hash::Hash;
use std::marker::PhantomData;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_job::Lane;

use crate::{QueryPhase, QueryPolicy};

use super::paged::PagedListSnapshot;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfinitePageOutput<P, C> {
    pub page: P,
    pub next_cursor: Option<C>,
    pub prev_cursor: Option<C>,
    pub total_hint: Option<u32>,
}

impl<P: Default, C> Default for InfinitePageOutput<P, C> {
    fn default() -> Self {
        Self {
            page: P::default(),
            next_cursor: None,
            prev_cursor: None,
            total_hint: None,
        }
    }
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

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> From<K>
    for InfiniteQueryKey<Q, K>
{
    fn from(key: K) -> Self {
        Self {
            key,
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
    pub page_cursors: Vec<(Option<C>, Option<C>)>,
    pub next_cursor: Option<C>,
    pub prev_cursor: Option<C>,
    pub has_next: bool,
    pub has_prev: bool,
    pub total_hint: Option<u32>,
    pub max_pages: Option<usize>,
    pub failed_direction: Option<InfinitePageDirection>,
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
            page_cursors: self.page_cursors.clone(),
            next_cursor: self.next_cursor.clone(),
            prev_cursor: self.prev_cursor.clone(),
            has_next: self.has_next,
            has_prev: self.has_prev,
            total_hint: self.total_hint,
            max_pages: self.max_pages,
            failed_direction: self.failed_direction,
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
            page_cursors: Vec::new(),
            next_cursor: None,
            prev_cursor: None,
            has_next: false,
            has_prev: false,
            total_hint: None,
            max_pages: None,
            failed_direction: None,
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
    pub attempt: u32,
    pub started_at_ms: i64,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct InfiniteRetryAt {
    pub retry_at_ms: i64,
    pub attempt: u32,
    pub direction: InfinitePageDirection,
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct InfiniteQuerySubscription<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
> {
    pub key: K,
    pub force: bool,
    pub policy: Option<QueryPolicy>,
    pub max_pages: Option<usize>,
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
            max_pages: self.max_pages,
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
            max_pages: None,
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
            max_pages: None,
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
    pub max_pages: Option<usize>,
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
            max_pages: self.max_pages,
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
            max_pages: None,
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
pub struct RetryInfinitePage<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static>
{
    pub key: K,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for RetryInfinitePage<Q, K>
{
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> From<K>
    for RetryInfinitePage<Q, K>
{
    fn from(key: K) -> Self {
        Self {
            key,
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct InfiniteCancelRequest<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
> {
    pub key: K,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> Clone
    for InfiniteCancelRequest<Q, K>
{
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

impl<Q: Send + Sync + 'static, K: Clone + Eq + Hash + Send + Sync + 'static> From<K>
    for InfiniteCancelRequest<Q, K>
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
    entries: Query<
        'w,
        's,
        (
            &'static InfiniteQueryKey<Q, K>,
            &'static QueryPhase,
            &'static InfinitePages<Q, P, C, E>,
            Option<&'static InfiniteInFlight>,
        ),
    >,
    fetch_writer: MessageWriter<'w, InfiniteFetchRequest<Q, K>>,
    next_writer: MessageWriter<'w, FetchNextPage<Q, K>>,
    prev_writer: MessageWriter<'w, FetchPreviousPage<Q, K>>,
    retry_writer: MessageWriter<'w, RetryInfinitePage<Q, K>>,
    cancel_writer: MessageWriter<'w, InfiniteCancelRequest<Q, K>>,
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

    pub fn retry_failed(&mut self, key: K) {
        self.retry_writer.write(RetryInfinitePage::from(key));
    }

    pub fn cancel(&mut self, key: K) {
        self.cancel_writer.write(InfiniteCancelRequest::from(key));
    }

    pub fn invalidate(&mut self, key: Option<K>) {
        self.invalidate_writer.write(InfiniteInvalidate::from(key));
    }

    pub fn pages(&self, key: &K) -> Option<InfinitePagesView<'_, Q, P, C, E>> {
        self.entries
            .iter()
            .find(|(entry_key, _, _, _)| &entry_key.key == key)
            .map(|(_, phase, pages, _)| (*phase, pages))
    }

    pub fn is_in_flight(&self, key: &K) -> bool {
        self.entries
            .iter()
            .find(|(entry_key, _, _, _)| &entry_key.key == key)
            .is_some_and(|(_, _, _, in_flight)| in_flight.is_some())
    }
}

impl<Q, K, C, T, E> InfiniteQueryClient<'_, '_, Q, K, C, Vec<T>, E>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    pub fn paged_snapshot(&self, key: &K) -> Option<PagedListSnapshot<T, E>> {
        self.entries
            .iter()
            .find(|(entry_key, _, _, _)| &entry_key.key == key)
            .map(|(_, phase, pages, in_flight)| PagedListSnapshot::from((*phase, pages, in_flight)))
    }
}
