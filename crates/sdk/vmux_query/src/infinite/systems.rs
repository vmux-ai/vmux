use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Active, Operation, OperationBundle, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet};
use vmux_time::{Clock, Deadline};

use crate::{
    QueryGcDeadline, QueryGcTimer, QueryPhase, QueryPolicy, QueryRetryTimer, QueryRuntimePlugin,
    QuerySet, QuerySubscriptionManaged, QueryTags,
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
            InfiniteRetryPlugin::<Q, K, C, P, E>::default(),
        ))
        .add_message::<InfiniteFetchRequest<Q, K>>()
        .add_message::<FetchNextPage<Q, K>>()
        .add_message::<FetchPreviousPage<Q, K>>()
        .add_message::<InfiniteCancelRequest<Q, K>>()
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
            (move |pending: Query<
                (Entity, &PendingInfiniteFetch<Q, K, C>, &OperationState),
                (
                    With<Operation>,
                    Without<BlockingTaskRunning<InfiniteTaskOutcome<Q, P, C, E>>>,
                ),
            >,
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
                (move |mut added: Query<
                    (&InfiniteQueryKey<Q, K>, &mut QueryTags),
                    Added<InfiniteQueryKey<Q, K>>,
                >| {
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

#[derive(SystemParam)]
struct PageDispatcher<'w, 's> {
    clock: Res<'w, Clock>,
    commands: Commands<'w, 's>,
}

impl PageDispatcher<'_, '_> {
    fn spawn_job<Q, K, C>(&mut self, key: K, cursor: Option<C>, lane: vmux_job::Lane) -> Entity
    where
        Q: Send + Sync + 'static,
        K: Clone + Eq + Hash + Send + Sync + 'static,
        C: Clone + Eq + Send + Sync + 'static,
    {
        self.commands
            .spawn((
                OperationBundle::named("vmux_query_page"),
                PendingInfiniteFetch::<Q, K, C> {
                    key,
                    cursor,
                    lane,
                    marker: PhantomData,
                },
            ))
            .id()
    }

    fn trim_front<Q, P, C, E>(&self, pages: &mut InfinitePages<Q, P, C, E>)
    where
        Q: Send + Sync + 'static,
        P: Clone + Send + Sync + 'static,
        C: Clone + Eq + Send + Sync + 'static,
        E: Clone + Send + Sync + 'static,
    {
        let Some(limit) = pages.max_pages else {
            return;
        };
        let cap = limit.max(1);
        if pages.pages.len() <= cap {
            return;
        }
        let excess = pages.pages.len() - cap;
        pages.pages.drain(..excess);
        if pages.page_cursors.len() >= excess {
            pages.page_cursors.drain(..excess);
            pages.prev_cursor = pages
                .page_cursors
                .first()
                .and_then(|(prev, _)| prev.clone());
            pages.next_cursor = pages.page_cursors.last().and_then(|(_, next)| next.clone());
            pages.has_prev = pages.prev_cursor.is_some();
            pages.has_next = pages.next_cursor.is_some();
        }
    }
}

fn dispatch_initial<Q, K, C, P, E>(
    mut requests: MessageReader<InfiniteFetchRequest<Q, K>>,
    mut entries: Query<(
        Entity,
        &InfiniteQueryKey<Q, K>,
        &mut InfinitePages<Q, P, C, E>,
        &mut QueryPhase,
        &mut QueryPolicy,
        &mut QueryTags,
        Option<&InfiniteInFlight>,
    )>,
    defaults: Res<InfiniteQueryDefaults<Q>>,
    mut dispatcher: PageDispatcher,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let now = dispatcher.clock.unix_millis();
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
            if request.max_pages.is_some() {
                pages.max_pages = request.max_pages;
                dispatcher.trim_front(&mut pages);
            }
            if !request.tags.is_empty() {
                tags.tags = request.tags.clone();
            }
            dispatcher
                .commands
                .entity(entity)
                .remove::<(QueryGcDeadline, Deadline<QueryGcTimer>)>();
            if request.managed {
                dispatcher
                    .commands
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
                dispatcher.commands.entity(running.job).try_despawn();
            }
            let job = dispatcher.spawn_job::<Q, K, C>(request.key.clone(), None, policy.lane);
            pages.error = None;
            pages.failed_direction = None;
            *phase = if pages.pages.is_empty() {
                QueryPhase::Pending
            } else {
                QueryPhase::Refreshing
            };
            dispatcher
                .commands
                .entity(entity)
                .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>()
                .insert(InfiniteInFlight {
                    job,
                    direction: InfinitePageDirection::Initial,
                    attempt: 1,
                    started_at_ms: now,
                });
            break;
        }
        if !matched && spawned_keys.insert(request.key.clone()) {
            let policy = request.policy.unwrap_or(defaults.policy);
            let job = dispatcher.spawn_job::<Q, K, C>(request.key.clone(), None, policy.lane);
            let spawned = dispatcher
                .commands
                .spawn((
                    Active,
                    InfiniteQueryKey::<Q, K> {
                        key: request.key.clone(),
                        marker: PhantomData,
                    },
                    InfinitePages::<Q, P, C, E> {
                        max_pages: request.max_pages,
                        ..InfinitePages::default()
                    },
                    QueryPhase::Pending,
                    policy,
                    QueryTags {
                        tags: request.tags.clone(),
                    },
                    InfiniteInFlight {
                        job,
                        direction: InfinitePageDirection::Initial,
                        attempt: 1,
                        started_at_ms: now,
                    },
                ))
                .id();
            if request.managed {
                dispatcher
                    .commands
                    .entity(spawned)
                    .insert(QuerySubscriptionManaged);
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
            &mut QueryPhase,
            &QueryPolicy,
        ),
        Without<InfiniteInFlight>,
    >,
    mut dispatcher: PageDispatcher,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let now = dispatcher.clock.unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, mut pages, mut phase, policy) in &mut entries {
            if entry_key.key != request.key
                || !pages.has_next
                || matches!(*phase, QueryPhase::Pending | QueryPhase::Refreshing)
                || !started.insert(entity)
            {
                continue;
            }
            let Some(cursor) = pages.next_cursor.clone() else {
                continue;
            };
            pages.error = None;
            pages.failed_direction = None;
            let job =
                dispatcher.spawn_job::<Q, K, C>(entry_key.key.clone(), Some(cursor), policy.lane);
            *phase = QueryPhase::Refreshing;
            dispatcher
                .commands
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
            &mut QueryPhase,
            &QueryPolicy,
        ),
        Without<InfiniteInFlight>,
    >,
    mut dispatcher: PageDispatcher,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let now = dispatcher.clock.unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, mut pages, mut phase, policy) in &mut entries {
            if entry_key.key != request.key
                || !pages.has_prev
                || matches!(*phase, QueryPhase::Pending | QueryPhase::Refreshing)
                || !started.insert(entity)
            {
                continue;
            }
            let Some(cursor) = pages.prev_cursor.clone() else {
                continue;
            };
            pages.error = None;
            pages.failed_direction = None;
            let job =
                dispatcher.spawn_job::<Q, K, C>(entry_key.key.clone(), Some(cursor), policy.lane);
            *phase = QueryPhase::Refreshing;
            dispatcher
                .commands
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
