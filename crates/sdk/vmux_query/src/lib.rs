use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_job::{JobSet, JobsPlugin, Lane};
use vmux_time::{DeadlinePlugin, TimePlugin};

pub use cache::{
    QueryCacheCancel, QueryCacheClient, QueryCacheFetch, QueryCacheInvalidate, QueryCacheMeta,
    QueryCachePlugin, QueryCacheSubscription, QueryFetchPending,
};
pub use infinite::{
    FetchNextPage, FetchPreviousPage, InfiniteFetchRequest, InfiniteInFlight, InfiniteInvalidate,
    InfinitePageDirection, InfinitePageJob, InfinitePageOutput, InfinitePages, InfiniteQueryClient,
    InfiniteQueryFetch, InfiniteQueryKey, InfiniteQueryPlugin, InfiniteQuerySubscription,
};
pub use mutation::{
    MutationClient, MutationCompleted, MutationFailed, MutationJob, MutationPhase, MutationPlugin,
    MutationRecord, MutationRequest, MutationRun,
};
pub use query::{
    QueryCancelRequest, QueryClient, QueryFetch, QueryFetchRequest, QueryGcDeadline, QueryInFlight,
    QueryInvalidate, QueryJob, QueryKey, QueryPlugin, QueryRetryAt, QuerySnapshot,
    QuerySubscription, QuerySubscriptionManaged,
};

mod cache;
mod infinite;
mod mutation;
mod query;

pub(crate) struct QueryRetryTimer;

pub(crate) struct QueryGcTimer;

pub struct QueryRuntimePlugin;

impl Plugin for QueryRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<QueryRetryTimer>::default(),
            DeadlinePlugin::<QueryGcTimer>::default(),
        ))
        .add_message::<QueryInvalidateTag>()
        .configure_sets(
            Update,
            (QuerySet::Invalidate, QuerySet::Dispatch)
                .chain()
                .before(JobSet::Submit),
        )
        .configure_sets(
            Update,
            (QuerySet::Collect, QuerySet::Reconcile, QuerySet::Evict)
                .chain()
                .after(JobSet::Collect),
        );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<TimePlugin>(),
            "QueryRuntimePlugin requires TimePlugin"
        );
        assert!(
            app.is_plugin_added::<JobsPlugin>(),
            "QueryRuntimePlugin requires JobsPlugin"
        );
    }
}

#[vmux_ecs::system_set]
pub enum QuerySet {
    Invalidate,
    Dispatch,
    Collect,
    Reconcile,
    Evict,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QueryPhase {
    #[default]
    Idle,
    Pending,
    Refreshing,
    Ready,
    Error,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryPolicy {
    pub stale_ms: i64,
    pub gc_ms: i64,
    pub retry_max: u32,
    pub retry_base_ms: i64,
    pub retry_max_ms: i64,
    pub lane: Lane,
}

impl Default for QueryPolicy {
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

pub(crate) struct QueryPolicyOps<'a>(pub(crate) &'a QueryPolicy);

impl QueryPolicyOps<'_> {
    pub(crate) fn retry_delay_ms(&self, attempt: u32) -> i64 {
        let shift = attempt.saturating_sub(1).min(30);
        let factor = 1_i64.checked_shl(shift).unwrap_or(i64::MAX);
        let base = self.0.retry_base_ms.max(0);
        base.saturating_mul(factor)
            .min(self.0.retry_max_ms.max(base))
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct QueryTags {
    pub tags: Vec<String>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct QueryInvalidateTag {
    pub tag: String,
}

impl From<String> for QueryInvalidateTag {
    fn from(tag: String) -> Self {
        Self { tag }
    }
}

impl From<&str> for QueryInvalidateTag {
    fn from(tag: &str) -> Self {
        Self {
            tag: tag.to_string(),
        }
    }
}
