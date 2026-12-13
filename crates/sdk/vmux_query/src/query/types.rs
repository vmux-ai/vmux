use std::hash::Hash;
use std::marker::PhantomData;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_job::{Job, Lane};

use crate::{QueryPhase, QueryPolicy};

pub trait QueryFetch: Send + Sync + 'static {
    type Key: Clone + Eq + Hash + Send + Sync + 'static;
    type Value: Clone + Send + Sync + 'static;
    type Error: Clone + From<String> + Send + Sync + 'static;

    fn fetch(key: Self::Key) -> Result<Self::Value, Self::Error>;

    fn policy() -> QueryPolicy {
        QueryPolicy::default()
    }

    fn tags(_key: &Self::Key) -> Vec<String> {
        Vec::new()
    }
}

pub struct QueryJob<Q: QueryFetch> {
    pub key: Q::Key,
    pub lane: Lane,
}

impl<Q: QueryFetch> Clone for QueryJob<Q> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            lane: self.lane,
        }
    }
}

impl<Q: QueryFetch> Job for QueryJob<Q> {
    type Output = Result<Q::Value, Q::Error>;

    fn run(self) -> Self::Output {
        Q::fetch(self.key)
    }

    fn lane(&self) -> Lane {
        self.lane
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct QueryKey<Q: QueryFetch> {
    pub key: Q::Key,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: QueryFetch> Clone for QueryKey<Q> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct QuerySnapshot<Q: QueryFetch> {
    pub data: Option<Q::Value>,
    pub error: Option<Q::Error>,
    pub fetched_at_ms: Option<i64>,
    pub revision: u64,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: QueryFetch> Clone for QuerySnapshot<Q> {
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

impl<Q: QueryFetch> Default for QuerySnapshot<Q> {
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
pub struct QuerySubscription<Q: QueryFetch> {
    pub key: Q::Key,
    pub force: bool,
    pub policy: Option<QueryPolicy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: QueryFetch> Clone for QuerySubscription<Q> {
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

impl<Q: QueryFetch> Default for QuerySubscription<Q>
where
    Q::Key: Default,
{
    fn default() -> Self {
        Self {
            key: Q::Key::default(),
            force: false,
            policy: None,
            tags: Vec::new(),
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct QueryFetchRequest<Q: QueryFetch> {
    pub key: Q::Key,
    pub force: bool,
    pub managed: bool,
    pub policy: Option<QueryPolicy>,
    pub tags: Vec<String>,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: QueryFetch> Clone for QueryFetchRequest<Q> {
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
pub struct QueryCancelRequest<Q: QueryFetch> {
    pub key: Q::Key,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: QueryFetch> Clone for QueryCancelRequest<Q> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

#[derive(Message, Debug)]
pub struct QueryInvalidate<Q: QueryFetch> {
    pub key: Option<Q::Key>,
    pub refetch_active: bool,
    pub marker: PhantomData<fn() -> Q>,
}

impl<Q: QueryFetch> Clone for QueryInvalidate<Q> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            refetch_active: self.refetch_active,
            marker: PhantomData,
        }
    }
}

impl<Q: QueryFetch> From<Option<Q::Key>> for QueryInvalidate<Q> {
    fn from(key: Option<Q::Key>) -> Self {
        Self {
            key,
            refetch_active: true,
            marker: PhantomData,
        }
    }
}

#[derive(SystemParam)]
pub struct QueryClient<'w, 's, Q: QueryFetch> {
    entries: Query<
        'w,
        's,
        (
            &'static QueryKey<Q>,
            &'static QueryPhase,
            &'static QuerySnapshot<Q>,
        ),
    >,
    fetch_writer: MessageWriter<'w, QueryFetchRequest<Q>>,
    cancel_writer: MessageWriter<'w, QueryCancelRequest<Q>>,
    invalidate_writer: MessageWriter<'w, QueryInvalidate<Q>>,
}

impl<Q: QueryFetch> QueryClient<'_, '_, Q> {
    pub fn fetch(&mut self, key: Q::Key) {
        self.fetch_writer.write(QueryFetchRequest {
            key,
            force: false,
            managed: false,
            policy: None,
            tags: Vec::new(),
            marker: PhantomData,
        });
    }

    pub fn force_fetch(&mut self, key: Q::Key) {
        self.fetch_writer.write(QueryFetchRequest {
            key,
            force: true,
            managed: false,
            policy: None,
            tags: Vec::new(),
            marker: PhantomData,
        });
    }

    pub fn cancel(&mut self, key: Q::Key) {
        self.cancel_writer.write(QueryCancelRequest {
            key,
            marker: PhantomData,
        });
    }

    pub fn invalidate(&mut self, key: Option<Q::Key>) {
        self.invalidate_writer.write(QueryInvalidate {
            key,
            refetch_active: true,
            marker: PhantomData,
        });
    }

    pub fn snapshot(&self, key: &Q::Key) -> Option<(QueryPhase, &QuerySnapshot<Q>)> {
        self.entries
            .iter()
            .find(|(entry_key, _, _)| &entry_key.key == key)
            .map(|(_, phase, snapshot)| (*phase, snapshot))
    }

    pub fn data(&self, key: &Q::Key) -> Option<&Q::Value> {
        self.snapshot(key)
            .and_then(|(_, snapshot)| snapshot.data.as_ref())
    }
}
