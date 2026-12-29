use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use vmux_job::{JobsPlugin, Lane};
use vmux_time::{DeadlinePlugin, TimePlugin};

pub use cache::{
    CacheCancel, CacheClient, CacheFetch, CacheInvalidate, CacheMeta, CacheSubscription,
    FetchPending, QueryCachePlugin,
};
pub use infinite::{
    FetchNextPage, FetchPreviousPage, InfiniteCancelRequest, InfiniteFetchRequest,
    InfiniteInFlight, InfiniteInvalidate, InfinitePageDirection, InfinitePageFetchFn,
    InfinitePageOutput, InfinitePages, InfinitePagesView, InfiniteQueryClient, InfiniteQueryKey,
    InfiniteQueryPlugin, InfiniteQuerySubscription, InfiniteRetryAt, PagedListSnapshot,
    RetryInfinitePage,
};
pub use mutation::{
    MutationCompleted, MutationFailed, MutationPhase, MutationPlugin, MutationRecord,
    MutationRequest,
};
pub use offline::{
    ConnectivityState, EnqueueMutationRequest, FlushMutation, OfflineMutationQueue,
    OfflineQueueOverflow, OfflineQueuePlugin,
};
pub use optimistic::{
    ApplyOptimisticRequest, CommitOptimisticRequest, OptimisticCommitted, OptimisticMutationPlugin,
    OptimisticRolledBack, OptimisticState, RollbackOptimisticRequest,
};
pub use query::{
    CancelRequest, Client, FetchRequest, GcDeadline, InFlight, Invalidate, Key, QueryPlugin,
    RetryAt, Snapshot, Subscription, SubscriptionManaged,
};
pub use schedule::QuerySet;

pub mod cache;
mod infinite;
mod mutation;
mod offline;
mod optimistic;
mod query;
mod schedule;

pub(crate) struct QueryRetryTimer;

pub(crate) struct QueryGcTimer;

#[vmux_ecs::plugin(
    requires(
        TimePlugin,
        JobsPlugin,
        DeadlinePlugin<QueryRetryTimer>,
        DeadlinePlugin<QueryGcTimer>,
        schedule::QuerySchedulePlugin,
    ),
    messages(InvalidateTag),
)]
pub struct QueryRuntimePlugin;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Pending,
    Refreshing,
    Ready,
    Error,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub stale_ms: i64,
    pub gc_ms: i64,
    pub retry_max: u32,
    pub retry_base_ms: i64,
    pub retry_max_ms: i64,
    pub lane: Lane,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            stale_ms: 30_000,
            gc_ms: 300_000,
            retry_max: 2,
            retry_base_ms: 500,
            retry_max_ms: 15_000,
            lane: Lane::Short,
        }
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub tags: Vec<String>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct InvalidateTag {
    pub tag: String,
}

impl From<String> for InvalidateTag {
    fn from(tag: String) -> Self {
        Self { tag }
    }
}

impl From<&str> for InvalidateTag {
    fn from(tag: &str) -> Self {
        Self {
            tag: tag.to_string(),
        }
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CacheTagRegistry {
    pub generations: BTreeMap<String, u64>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct InvalidateTagRequest {
    pub registry: Entity,
    pub tag: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CacheTagInvalidated {
    pub registry: Entity,
    pub tag: String,
    pub generation: u64,
}
