use std::hash::Hash;
use std::marker::PhantomData;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_job::{Job, Lane};

use crate::{QueryPhase, QueryPolicy};

pub trait InfiniteQueryFetch: Send + Sync + 'static {
    type Key: Clone + Eq + Hash + Send + Sync + 'static;
    type Cursor: Clone + Eq + Send + Sync + 'static;
    type Page: Clone + Send + Sync + 'static;
    type Error: Clone + From<String> + Send + Sync + 'static;

    fn fetch_page(
        key: Self::Key,
        cursor: Option<Self::Cursor>,
    ) -> Result<InfinitePageOutput<Self::Page, Self::Cursor>, Self::Error>;

    fn policy() -> QueryPolicy {
        QueryPolicy::default()
    }

    fn tags(_key: &Self::Key) -> Vec<String> {
        Vec::new()
    }
}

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

pub struct InfinitePageJob<Q: InfiniteQueryFetch> {
    pub key: Q::Key,
    pub cursor: Option<Q::Cursor>,
    pub lane: Lane,
}

impl<Q: InfiniteQueryFetch> Clone for InfinitePageJob<Q> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            cursor: self.cursor.clone(),
            lane: self.lane,
        }
    }
}

impl<Q: InfiniteQueryFetch> Job for InfinitePageJob<Q> {
    type Output = Result<InfinitePageOutput<Q::Page, Q::Cursor>, Q::Error>;

    fn run(self) -> Self::Output {
        Q::fetch_page(self.key, self.cursor)
    }

    fn lane(&self) -> Lane {
        self.lane
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct InfiniteQueryKey<Q: InfiniteQueryFetch> {
    pub key: Q::Key,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: InfiniteQueryFetch> Clone for InfiniteQueryKey<Q> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct InfinitePages<Q: InfiniteQueryFetch> {
    pub pages: Vec<Q::Page>,
    pub next_cursor: Option<Q::Cursor>,
    pub prev_cursor: Option<Q::Cursor>,
    pub has_next: bool,
    pub has_prev: bool,
    pub error: Option<Q::Error>,
    pub fetched_at_ms: Option<i64>,
    pub revision: u64,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: InfiniteQueryFetch> Clone for InfinitePages<Q> {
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

impl<Q: InfiniteQueryFetch> Default for InfinitePages<Q> {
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
pub struct InfiniteQuerySubscription<Q: InfiniteQueryFetch> {
    pub key: Q::Key,
    pub force: bool,
    pub policy: Option<QueryPolicy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: InfiniteQueryFetch> Clone for InfiniteQuerySubscription<Q> {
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

#[derive(Message, Debug)]
pub struct InfiniteFetchRequest<Q: InfiniteQueryFetch> {
    pub key: Q::Key,
    pub force: bool,
    pub managed: bool,
    pub policy: Option<QueryPolicy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: InfiniteQueryFetch> Clone for InfiniteFetchRequest<Q> {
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

#[derive(Message, Debug)]
pub struct FetchNextPage<Q: InfiniteQueryFetch> {
    pub key: Q::Key,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: InfiniteQueryFetch> Clone for FetchNextPage<Q> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct FetchPreviousPage<Q: InfiniteQueryFetch> {
    pub key: Q::Key,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: InfiniteQueryFetch> Clone for FetchPreviousPage<Q> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct InfiniteInvalidate<Q: InfiniteQueryFetch> {
    pub key: Option<Q::Key>,
    pub refetch_active: bool,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: InfiniteQueryFetch> Clone for InfiniteInvalidate<Q> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            refetch_active: self.refetch_active,
            marker: PhantomData,
        }
    }
}

impl<Q: InfiniteQueryFetch> From<Option<Q::Key>> for InfiniteInvalidate<Q> {
    fn from(key: Option<Q::Key>) -> Self {
        Self {
            key,
            refetch_active: true,
            marker: PhantomData,
        }
    }
}

#[derive(SystemParam)]
pub struct InfiniteQueryClient<'w, 's, Q: InfiniteQueryFetch> {
    entries: Query<
        'w,
        's,
        (
            &'static InfiniteQueryKey<Q>,
            &'static QueryPhase,
            &'static InfinitePages<Q>,
        ),
    >,
    fetch_writer: MessageWriter<'w, InfiniteFetchRequest<Q>>,
    next_writer: MessageWriter<'w, FetchNextPage<Q>>,
    prev_writer: MessageWriter<'w, FetchPreviousPage<Q>>,
    invalidate_writer: MessageWriter<'w, InfiniteInvalidate<Q>>,
}

impl<Q: InfiniteQueryFetch> InfiniteQueryClient<'_, '_, Q> {
    pub fn fetch(&mut self, key: Q::Key) {
        self.fetch_writer.write(InfiniteFetchRequest {
            key,
            force: false,
            managed: false,
            policy: None,
            tags: Vec::new(),
            marker: PhantomData,
        });
    }

    pub fn fetch_next(&mut self, key: Q::Key) {
        self.next_writer.write(FetchNextPage {
            key,
            marker: PhantomData,
        });
    }

    pub fn fetch_previous(&mut self, key: Q::Key) {
        self.prev_writer.write(FetchPreviousPage {
            key,
            marker: PhantomData,
        });
    }

    pub fn invalidate(&mut self, key: Option<Q::Key>) {
        self.invalidate_writer.write(InfiniteInvalidate {
            key,
            refetch_active: true,
            marker: PhantomData,
        });
    }

    pub fn pages(&self, key: &Q::Key) -> Option<(QueryPhase, &InfinitePages<Q>)> {
        self.entries
            .iter()
            .find(|(entry_key, _, _)| &entry_key.key == key)
            .map(|(_, phase, pages)| (*phase, pages))
    }
}
