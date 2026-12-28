use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, Operation, OperationBundle, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, JobSet, JobWake,
};
use vmux_time::{Clock, Deadline};

use crate::{
    GcDeadline, Phase, Policy, QueryGcTimer, QueryRetryTimer, QueryRuntimePlugin, QuerySet,
    SubscriptionManaged, Tags,
};

use super::collect::InfiniteCollectPlugin;
use super::invalidate::InfiniteInvalidatePlugin;
use super::retry::InfiniteRetryPlugin;
use super::subscription::InfiniteQuerySubscriptionPlugin;
use super::types::{
    FetchNextPage, FetchPreviousPage, InfiniteCancelRequest, InfiniteFetchRequest,
    InfiniteInFlight, InfinitePageDirection, InfinitePageOutput, InfinitePages, InfiniteQueryKey,
    InfiniteRetryAt, InfiniteTaskOutcome, PendingInfiniteFetch,
};

pub type InfinitePageFetchFn<K, C, P, E> = fn(K, Option<C>) -> Result<InfinitePageOutput<P, C>, E>;

#[vmux_ecs::plugin(
    requires(QueryRuntimePlugin),
    messages(
        InfiniteFetchRequest<Q, K>,
        FetchNextPage<Q, K>,
        FetchPreviousPage<Q, K>,
        InfiniteCancelRequest<Q, K>,
    ),
    non_unique,
    configure,
)]
pub struct InfiniteQueryPlugin<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static = String,
> {
    fetch_page: InfinitePageFetchFn<K, C, P, E>,
    policy: Policy,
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
            policy: Policy::default(),
            tags: None,
            marker: PhantomData,
        }
    }

    pub fn for_query(_query: Q, fetch_page: InfinitePageFetchFn<K, C, P, E>) -> Self {
        Self::new(fetch_page)
    }

    pub fn with_policy(self, policy: Policy) -> Self {
        Self { policy, ..self }
    }

    pub fn with_tags(self, tags: fn(&K) -> Vec<String>) -> Self {
        Self {
            tags: Some(tags),
            ..self
        }
    }

    fn configure(&self, app: &mut App) {
        let mut existing = app.world_mut().query::<&InfiniteQueryDefaults<Q>>();
        if existing.iter(app.world()).next().is_some() {
            return;
        }
        let fetch_page = self.fetch_page;
        let defaults = InfiniteQueryDefaults::<Q> {
            policy: self.policy,
            marker: PhantomData,
        };
        app.world_mut()
            .spawn((Name::new("Infinite query defaults"), defaults));
        app.add_plugins((
            BlockingTaskPlugin::<InfiniteTaskOutcome<Q, P, C, E>>::default(),
            InfiniteQuerySubscriptionPlugin::<Q, K>::default(),
            InfiniteInvalidatePlugin::<Q, K, C, P, E>::default(),
            InfiniteCollectPlugin::<Q, K, C, P, E>::default(),
            InfiniteRetryPlugin::<Q, K, C, P, E>::default(),
        ))
        .add_systems(
            Update,
            (
                (
                    fetch_initial::<Q, K, C, P, E>,
                    fetch_next::<Q, K, C, P, E>,
                    fetch_previous::<Q, K, C, P, E>,
                )
                    .chain()
                    .in_set(QuerySet::Dispatch),
                (move |pending: Query<
                    (Entity, &PendingInfiniteFetch<Q, K, C>, &OperationState),
                    (
                        With<Operation>,
                        Without<BlockingTaskRunning<InfiniteTaskOutcome<Q, P, C, E>>>,
                    ),
                >,
                       rt: Res<BlockingRuntime>,
                       wake: Option<Res<JobWake>>,
                       mut cmd: Commands| {
                    for (entity, req, state) in &pending {
                        if !matches!(state, OperationState::Pending | OperationState::Running) {
                            continue;
                        }
                        let (key, cursor) = (req.key.clone(), req.cursor.clone());
                        let work = move |_| InfiniteTaskOutcome::<Q, P, C, E> {
                            result: fetch_page(key, cursor),
                            marker: PhantomData,
                        };
                        let args = (&*rt, wake.as_deref(), &mut cmd, entity, req.lane, work);
                        if BlockingTaskSpawned::from(args).0 {
                            cmd.entity(entity)
                                .try_remove::<PendingInfiniteFetch<Q, K, C>>()
                                .try_insert(OperationState::Running);
                        }
                    }
                })
                .in_set(JobSet::Submit),
            ),
        );
        if let Some(extract_tags) = self.tags {
            app.add_systems(
                Update,
                (move |mut added: Query<
                    (&InfiniteQueryKey<Q, K>, &mut Tags),
                    Added<InfiniteQueryKey<Q, K>>,
                >| {
                    for (entry_key, mut tags) in &mut added {
                        if tags.tags.is_empty() {
                            tags.tags = extract_tags(&entry_key.key);
                        }
                    }
                })
                .after(fetch_initial::<Q, K, C, P, E>)
                .in_set(QuerySet::Dispatch),
            );
        }
    }
}

#[derive(Component)]
struct InfiniteQueryDefaults<Q: Send + Sync + 'static> {
    policy: Policy,
    marker: PhantomData<fn() -> Q>,
}

impl<Q, K, C> From<(K, Option<C>, vmux_job::Lane)> for PendingInfiniteFetch<Q, K, C>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
{
    fn from((key, cursor, lane): (K, Option<C>, vmux_job::Lane)) -> Self {
        Self {
            key,
            cursor,
            lane,
            marker: PhantomData,
        }
    }
}

impl From<(Entity, InfinitePageDirection, i64)> for InfiniteInFlight {
    fn from((job, direction, started_at_ms): (Entity, InfinitePageDirection, i64)) -> Self {
        Self {
            job,
            direction,
            attempt: 1,
            started_at_ms,
        }
    }
}

fn fetch_initial<Q, K, C, P, E>(
    mut requests: MessageReader<InfiniteFetchRequest<Q, K>>,
    mut entries: Query<(
        Entity,
        &InfiniteQueryKey<Q, K>,
        &mut InfinitePages<Q, P, C, E>,
        &mut Phase,
        &mut Policy,
        &mut Tags,
        Option<&InfiniteInFlight>,
    )>,
    defaults: Single<&InfiniteQueryDefaults<Q>>,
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
        for (entity, entry_key, mut pages, mut phase, mut policy, mut tags, in_flight) in
            &mut entries
        {
            if entry_key.key != request.key {
                continue;
            }
            matched = true;
            if let Some(override_policy) = request.policy {
                *policy = override_policy;
            }
            if let Some(limit) = request.max_pages {
                pages.max_pages = Some(limit);
                let cap = limit.max(1);
                if pages.pages.len() > cap {
                    let excess = pages.pages.len() - cap;
                    pages.pages.drain(..excess);
                    if pages.page_cursors.len() >= excess {
                        pages.page_cursors.drain(..excess);
                        pages.prev_cursor = pages.page_cursors.first().and_then(|(p, _)| p.clone());
                        pages.next_cursor = pages.page_cursors.last().and_then(|(_, n)| n.clone());
                        (pages.has_prev, pages.has_next) =
                            (pages.prev_cursor.is_some(), pages.next_cursor.is_some());
                    }
                }
            }
            if !request.tags.is_empty() {
                tags.tags = request.tags.clone();
            }
            let mut ec = commands.entity(entity);
            ec.remove::<(GcDeadline, Deadline<QueryGcTimer>)>();
            if request.managed {
                ec.insert((Active, SubscriptionManaged));
            }
            let fresh = pages
                .fetched_at_ms
                .is_some_and(|t| now.saturating_sub(t) < policy.stale_ms);
            if (!request.force && (in_flight.is_some() || fresh)) || !dispatched.insert(entity) {
                break;
            }
            if let Some(running) = in_flight {
                commands.entity(running.job).try_despawn();
            }
            let pending =
                PendingInfiniteFetch::<Q, K, C>::from((request.key.clone(), None, policy.lane));
            let job = commands
                .spawn((OperationBundle::named("vmux_query_page"), pending))
                .id();
            (pages.error, pages.failed_direction) = (None, None);
            *phase = if pages.pages.is_empty() {
                Phase::Pending
            } else {
                Phase::Refreshing
            };
            let flight = InfiniteInFlight::from((job, InfinitePageDirection::Initial, now));
            commands
                .entity(entity)
                .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>()
                .insert(flight);
            break;
        }
        if !matched && spawned_keys.insert(request.key.clone()) {
            let policy = request.policy.unwrap_or(defaults.policy);
            let pending =
                PendingInfiniteFetch::<Q, K, C>::from((request.key.clone(), None, policy.lane));
            let job = commands
                .spawn((OperationBundle::named("vmux_query_page"), pending))
                .id();
            let pages = InfinitePages::<Q, P, C, E> {
                max_pages: request.max_pages,
                ..InfinitePages::default()
            };
            let tags = Tags {
                tags: request.tags.clone(),
            };
            let flight = InfiniteInFlight::from((job, InfinitePageDirection::Initial, now));
            let mut spawned = commands.spawn((
                Active,
                InfiniteQueryKey::<Q, K>::from(request.key.clone()),
                pages,
                Phase::Pending,
                policy,
                tags,
                flight,
            ));
            if request.managed {
                spawned.insert(SubscriptionManaged);
            }
        }
    }
}

fn fetch_next<Q, K, C, P, E>(
    mut requests: MessageReader<FetchNextPage<Q, K>>,
    mut entries: Query<
        (
            Entity,
            &InfiniteQueryKey<Q, K>,
            &mut InfinitePages<Q, P, C, E>,
            &mut Phase,
            &Policy,
        ),
        Without<InfiniteInFlight>,
    >,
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
        for (entity, entry_key, mut pages, mut phase, policy) in &mut entries {
            if entry_key.key != request.key
                || !pages.has_next
                || matches!(*phase, Phase::Pending | Phase::Refreshing)
                || !started.insert(entity)
            {
                continue;
            }
            let Some(cursor) = pages.next_cursor.clone() else {
                continue;
            };
            pages.error = None;
            pages.failed_direction = None;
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
            *phase = Phase::Refreshing;
            commands
                .entity(entity)
                .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>()
                .insert(InfiniteInFlight {
                    job,
                    direction: InfinitePageDirection::Next,
                    attempt: 1,
                    started_at_ms: now,
                });
        }
    }
}

fn fetch_previous<Q, K, C, P, E>(
    mut requests: MessageReader<FetchPreviousPage<Q, K>>,
    mut entries: Query<
        (
            Entity,
            &InfiniteQueryKey<Q, K>,
            &mut InfinitePages<Q, P, C, E>,
            &mut Phase,
            &Policy,
        ),
        Without<InfiniteInFlight>,
    >,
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
        for (entity, entry_key, mut pages, mut phase, policy) in &mut entries {
            if entry_key.key != request.key
                || !pages.has_prev
                || matches!(*phase, Phase::Pending | Phase::Refreshing)
                || !started.insert(entity)
            {
                continue;
            }
            let Some(cursor) = pages.prev_cursor.clone() else {
                continue;
            };
            pages.error = None;
            pages.failed_direction = None;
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
            *phase = Phase::Refreshing;
            commands
                .entity(entity)
                .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>()
                .insert(InfiniteInFlight {
                    job,
                    direction: InfinitePageDirection::Previous,
                    attempt: 1,
                    started_at_ms: now,
                });
        }
    }
}
