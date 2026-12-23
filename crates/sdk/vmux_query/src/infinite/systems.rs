use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, Operation, OperationBundle, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet};
use vmux_time::{Clock, Deadline};

use crate::{
    QueryGcDeadline, QueryGcTimer, QueryPhase, QueryPolicy, QueryRuntimePlugin, QuerySet,
    QuerySubscriptionManaged, QueryTags,
};

use super::collect::InfiniteCollectPlugin;
use super::invalidate::InfiniteInvalidatePlugin;
use super::subscription::InfiniteQuerySubscriptionPlugin;
use super::types::{
    FetchNextPage, FetchPreviousPage, InfiniteFetchRequest, InfiniteInFlight,
    InfinitePageDirection, InfinitePageOutput, InfinitePages, InfiniteQueryKey,
    InfiniteTaskOutcome, PendingInfiniteFetch,
};

pub type InfinitePageFetchFn<K, C, P, E> = fn(K, Option<C>) -> Result<InfinitePageOutput<P, C>, E>;

pub struct InfiniteQueryPlugin<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static = String,
> {
    fetch_page: InfinitePageFetchFn<K, C, P, E>,
    policy: QueryPolicy,
    tags: Option<fn(&K) -> Vec<String>>,
    marker: PhantomData<fn() -> Q>,
}

impl<Q, K, C, P, E> InfiniteQueryPlugin<Q, K, C, P, E>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
{
    pub fn new(fetch_page: InfinitePageFetchFn<K, C, P, E>) -> Self {
        Self {
            fetch_page,
            policy: QueryPolicy::default(),
            tags: None,
            marker: PhantomData,
        }
    }

    pub fn with_policy(mut self, policy: QueryPolicy) -> Self {
        self.policy = policy;
        self
    }

    pub fn with_tags(mut self, tags: fn(&K) -> Vec<String>) -> Self {
        self.tags = Some(tags);
        self
    }
}

impl<Q, K, C, P, E> Plugin for InfiniteQueryPlugin<Q, K, C, P, E>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<InfiniteQueryDefaults<Q>>() {
            return;
        }
        let fetch_page = self.fetch_page;
        app.insert_resource(InfiniteQueryDefaults::<Q> {
            policy: self.policy,
            marker: PhantomData,
        })
        .add_plugins((
            BlockingTaskPlugin::<InfiniteTaskOutcome<Q, P, C, E>>::default(),
            InfiniteQuerySubscriptionPlugin::<Q, K>::default(),
            InfiniteInvalidatePlugin::<Q, K, C, P, E>::default(),
            InfiniteCollectPlugin::<Q, K, C, P, E>::default(),
        ))
        .add_message::<InfiniteFetchRequest<Q, K>>()
        .add_message::<FetchNextPage<Q, K>>()
        .add_message::<FetchPreviousPage<Q, K>>()
        .add_systems(
            Update,
            (
                dispatch_initial::<Q, K, C, P, E>,
                fetch_next::<Q, K, C, P, E>,
                fetch_previous::<Q, K, C, P, E>,
            )
                .chain()
                .in_set(QuerySet::Dispatch),
        )
        .add_systems(
            Update,
            (move |pending: PendingInfiniteTasks<Q, K, C, P, E>,
                   mut submit: BlockingSubmit,
                   mut commands: Commands| {
                for (entity, request, state) in &pending {
                    if !matches!(state, OperationState::Pending | OperationState::Running) {
                        continue;
                    }
                    let key = request.key.clone();
                    let cursor = request.cursor.clone();
                    if submit.spawn(entity, request.lane, move || InfiniteTaskOutcome::<
                        Q,
                        P,
                        C,
                        E,
                    > {
                        result: fetch_page(key, cursor),
                        marker: PhantomData,
                    }) {
                        commands
                            .entity(entity)
                            .try_remove::<PendingInfiniteFetch<Q, K, C>>()
                            .try_insert(OperationState::Running);
                    }
                }
            })
            .in_set(JobSet::Submit),
        );
        if let Some(extract_tags) = self.tags {
            app.add_systems(
                Update,
                (move |mut added: AddedInfiniteTags<Q, K>| {
                    for (entry_key, mut tags) in &mut added {
                        if tags.tags.is_empty() {
                            tags.tags = extract_tags(&entry_key.key);
                        }
                    }
                })
                .after(dispatch_initial::<Q, K, C, P, E>)
                .in_set(QuerySet::Dispatch),
            );
        }
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<QueryRuntimePlugin>(),
            "InfiniteQueryPlugin requires QueryRuntimePlugin"
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Resource)]
struct InfiniteQueryDefaults<Q: Send + Sync + 'static> {
    policy: QueryPolicy,
    marker: PhantomData<fn() -> Q>,
}

type AddedInfiniteTags<'w, 's, Q, K> = Query<
    'w,
    's,
    (&'static InfiniteQueryKey<Q, K>, &'static mut QueryTags),
    Added<InfiniteQueryKey<Q, K>>,
>;

type DispatchPages<'w, 's, Q, K, C, P, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static InfiniteQueryKey<Q, K>,
        &'static InfinitePages<Q, P, C, E>,
        &'static mut QueryPhase,
        &'static mut QueryPolicy,
        &'static mut QueryTags,
        Option<&'static InfiniteInFlight>,
    ),
>;

type IdlePages<'w, 's, Q, K, C, P, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static InfiniteQueryKey<Q, K>,
        &'static InfinitePages<Q, P, C, E>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
    ),
    Without<InfiniteInFlight>,
>;

type PendingInfiniteTasks<'w, 's, Q, K, C, P, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingInfiniteFetch<Q, K, C>,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<InfiniteTaskOutcome<Q, P, C, E>>>,
    ),
>;

fn dispatch_initial<Q, K, C, P, E>(
    mut requests: MessageReader<InfiniteFetchRequest<Q, K>>,
    mut entries: DispatchPages<Q, K, C, P, E>,
    defaults: Res<InfiniteQueryDefaults<Q>>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let now = clock.unix_millis();
    let (mut spawned_keys, mut dispatched) = (HashSet::<K>::new(), HashSet::<Entity>::new());
    for request in requests.read() {
        let mut matched = false;
        for (entity, entry_key, pages, mut phase, mut policy, mut tags, in_flight) in &mut entries {
            if entry_key.key != request.key {
                continue;
            }
            matched = true;
            if let Some(override_policy) = request.policy {
                *policy = override_policy;
            }
            if !request.tags.is_empty() {
                tags.tags = request.tags.clone();
            }
            commands
                .entity(entity)
                .remove::<(QueryGcDeadline, Deadline<QueryGcTimer>)>();
            if request.managed {
                commands
                    .entity(entity)
                    .insert((Active, QuerySubscriptionManaged));
            }
            let fresh = pages
                .fetched_at_ms
                .is_some_and(|fetched_at| now.saturating_sub(fetched_at) < policy.stale_ms);
            if (!request.force && (in_flight.is_some() || fresh)) || !dispatched.insert(entity) {
                break;
            }
            if let Some(running) = in_flight {
                commands.entity(running.job).try_despawn();
            }
            let job = commands
                .spawn((
                    OperationBundle::named("vmux_query_page"),
                    PendingInfiniteFetch::<Q, K, C> {
                        key: request.key.clone(),
                        cursor: None,
                        lane: policy.lane,
                        marker: PhantomData,
                    },
                ))
                .id();
            *phase = if pages.pages.is_empty() {
                QueryPhase::Pending
            } else {
                QueryPhase::Refreshing
            };
            commands.entity(entity).insert(InfiniteInFlight {
                job,
                direction: InfinitePageDirection::Initial,
                started_at_ms: now,
            });
            break;
        }
        if !matched && spawned_keys.insert(request.key.clone()) {
            let policy = request.policy.unwrap_or(defaults.policy);
            let job = commands
                .spawn((
                    OperationBundle::named("vmux_query_page"),
                    PendingInfiniteFetch::<Q, K, C> {
                        key: request.key.clone(),
                        cursor: None,
                        lane: policy.lane,
                        marker: PhantomData,
                    },
                ))
                .id();
            let spawned = commands
                .spawn((
                    Active,
                    InfiniteQueryKey::<Q, K> {
                        key: request.key.clone(),
                        marker: PhantomData,
                    },
                    InfinitePages::<Q, P, C, E>::default(),
                    QueryPhase::Pending,
                    policy,
                    QueryTags {
                        tags: request.tags.clone(),
                    },
                    InfiniteInFlight {
                        job,
                        direction: InfinitePageDirection::Initial,
                        started_at_ms: now,
                    },
                ))
                .id();
            if request.managed {
                commands.entity(spawned).insert(QuerySubscriptionManaged);
            }
        }
    }
}

fn fetch_next<Q, K, C, P, E>(
    mut requests: MessageReader<FetchNextPage<Q, K>>,
    mut entries: IdlePages<Q, K, C, P, E>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let now = clock.unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, pages, mut phase, policy) in &mut entries {
            if entry_key.key != request.key || !pages.has_next || !started.insert(entity) {
                continue;
            }
            let Some(cursor) = pages.next_cursor.clone() else {
                continue;
            };
            let job = commands
                .spawn((
                    OperationBundle::named("vmux_query_page"),
                    PendingInfiniteFetch::<Q, K, C> {
                        key: entry_key.key.clone(),
                        cursor: Some(cursor),
                        lane: policy.lane,
                        marker: PhantomData,
                    },
                ))
                .id();
            *phase = QueryPhase::Refreshing;
            commands.entity(entity).insert(InfiniteInFlight {
                job,
                direction: InfinitePageDirection::Next,
                started_at_ms: now,
            });
        }
    }
}

fn fetch_previous<Q, K, C, P, E>(
    mut requests: MessageReader<FetchPreviousPage<Q, K>>,
    mut entries: IdlePages<Q, K, C, P, E>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let now = clock.unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, pages, mut phase, policy) in &mut entries {
            if entry_key.key != request.key || !pages.has_prev || !started.insert(entity) {
                continue;
            }
            let Some(cursor) = pages.prev_cursor.clone() else {
                continue;
            };
            let job = commands
                .spawn((
                    OperationBundle::named("vmux_query_page"),
                    PendingInfiniteFetch::<Q, K, C> {
                        key: entry_key.key.clone(),
                        cursor: Some(cursor),
                        lane: policy.lane,
                        marker: PhantomData,
                    },
                ))
                .id();
            *phase = QueryPhase::Refreshing;
            commands.entity(entity).insert(InfiniteInFlight {
                job,
                direction: InfinitePageDirection::Previous,
                started_at_ms: now,
            });
        }
    }
}
