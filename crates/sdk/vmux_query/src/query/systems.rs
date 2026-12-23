use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, Operation, OperationBundle, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, JobSet,
};
use vmux_time::{Clock, Deadline};

use crate::{
    QueryGcTimer, QueryPhase, QueryPolicy, QueryRetryTimer, QueryRuntimePlugin, QuerySet, QueryTags,
};

use super::invalidate::QueryInvalidatePlugin;
use super::subscription::QuerySubscriptionPlugin;
use super::types::{
    PendingQueryFetch, QueryFetchRequest, QueryGcDeadline, QueryInFlight, QueryKey, QueryRetryAt,
    QuerySnapshot, QuerySubscriptionManaged, QueryTaskOutcome,
};

pub struct QueryPlugin<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static = String,
> {
    fetch: fn(K) -> Result<V, E>,
    policy: QueryPolicy,
    tags: Option<fn(&K) -> Vec<String>>,
    marker: PhantomData<fn() -> Q>,
}

impl<Q, K, V, E> QueryPlugin<Q, K, V, E>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
{
    pub fn new(fetch: fn(K) -> Result<V, E>) -> Self {
        Self {
            fetch,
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

impl<Q, K, V, E> Plugin for QueryPlugin<Q, K, V, E>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<QueryDefaults<Q>>() {
            return;
        }
        let fetch = self.fetch;
        app.insert_resource(QueryDefaults::<Q> {
            policy: self.policy,
            marker: PhantomData,
        })
        .add_plugins((
            BlockingTaskPlugin::<QueryTaskOutcome<Q, V, E>>::default(),
            QuerySubscriptionPlugin::<Q, K>::default(),
            QueryInvalidatePlugin::<Q, K, V, E>::default(),
        ))
        .add_message::<QueryFetchRequest<Q, K>>()
        .add_systems(
            Update,
            (dispatch::<Q, K, V, E>, retry_due::<Q, K, V, E>)
                .chain()
                .in_set(QuerySet::Dispatch),
        )
        .add_systems(
            Update,
            (move |pending: PendingQueryTasks<Q, K, V, E>,
                   mut submit: BlockingSubmit,
                   mut commands: Commands| {
                for (entity, request, state) in &pending {
                    if !matches!(state, OperationState::Pending | OperationState::Running) {
                        continue;
                    }
                    let key = request.key.clone();
                    if submit.spawn(entity, request.lane, move || QueryTaskOutcome::<Q, V, E> {
                        result: fetch(key),
                        marker: PhantomData,
                    }) {
                        commands
                            .entity(entity)
                            .try_remove::<PendingQueryFetch<Q, K>>()
                            .try_insert(OperationState::Running);
                    }
                }
            })
            .in_set(JobSet::Submit),
        )
        .add_systems(Update, collect::<Q, V, E>.in_set(QuerySet::Collect))
        .add_systems(Update, evict::<Q, K>.in_set(QuerySet::Evict));
        if let Some(extract_tags) = self.tags {
            app.add_systems(
                Update,
                (move |mut added: AddedQueryTags<Q, K>| {
                    for (entry_key, mut tags) in &mut added {
                        if tags.tags.is_empty() {
                            tags.tags = extract_tags(&entry_key.key);
                        }
                    }
                })
                .after(dispatch::<Q, K, V, E>)
                .in_set(QuerySet::Dispatch),
            );
        }
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<QueryRuntimePlugin>(),
            "QueryPlugin requires QueryRuntimePlugin"
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Resource)]
struct QueryDefaults<Q: Send + Sync + 'static> {
    policy: QueryPolicy,
    marker: PhantomData<fn() -> Q>,
}

type AddedQueryTags<'w, 's, Q, K> =
    Query<'w, 's, (&'static QueryKey<Q, K>, &'static mut QueryTags), Added<QueryKey<Q, K>>>;

type DispatchEntries<'w, 's, Q, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryKey<Q, K>,
        &'static QuerySnapshot<Q, V, E>,
        &'static mut QueryPhase,
        &'static mut QueryPolicy,
        &'static mut QueryTags,
        Option<&'static QueryInFlight>,
    ),
>;

type RetryEntries<'w, 's, Q, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryKey<Q, K>,
        &'static QuerySnapshot<Q, V, E>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        &'static QueryRetryAt,
    ),
    (Without<QueryInFlight>, With<Active>),
>;

type PendingQueryTasks<'w, 's, Q, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingQueryFetch<Q, K>,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<QueryTaskOutcome<Q, V, E>>>,
    ),
>;

type CompletedQueryTasks<'w, 's, Q, V, E> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static QueryTaskOutcome<Q, V, E>>,
        Option<&'static BlockingTaskFailed<QueryTaskOutcome<Q, V, E>>>,
    ),
    (
        With<Operation>,
        Or<(
            With<QueryTaskOutcome<Q, V, E>>,
            With<BlockingTaskFailed<QueryTaskOutcome<Q, V, E>>>,
        )>,
    ),
>;

type CollectEntries<'w, 's, Q, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut QuerySnapshot<Q, V, E>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        &'static QueryInFlight,
        Has<Active>,
    ),
>;

type InactiveEntries<'w, 's, Q, K> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryPolicy,
        Option<&'static QueryGcDeadline>,
        Option<&'static QueryInFlight>,
        Has<QueryRetryAt>,
    ),
    (With<QueryKey<Q, K>>, Without<Active>),
>;

type ActiveDeadlines<'w, 's, Q, K> =
    Query<'w, 's, Entity, (With<QueryKey<Q, K>>, With<Active>, With<QueryGcDeadline>)>;

fn dispatch<Q, K, V, E>(
    mut requests: MessageReader<QueryFetchRequest<Q, K>>,
    mut entries: DispatchEntries<Q, K, V, E>,
    defaults: Res<QueryDefaults<Q>>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let now = clock.unix_millis();
    let (mut spawned_keys, mut dispatched) = (HashSet::<K>::new(), HashSet::<Entity>::new());
    for request in requests.read() {
        let mut matched = false;
        for (entity, entry_key, snapshot, mut phase, mut policy, mut tags, in_flight) in
            &mut entries
        {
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
            let fresh = snapshot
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
                    OperationBundle::named("vmux_query"),
                    PendingQueryFetch::<Q, K> {
                        key: request.key.clone(),
                        lane: policy.lane,
                        marker: PhantomData,
                    },
                ))
                .id();
            *phase = if snapshot.data.is_some() {
                QueryPhase::Refreshing
            } else {
                QueryPhase::Pending
            };
            commands
                .entity(entity)
                .remove::<(QueryRetryAt, Deadline<QueryRetryTimer>)>()
                .insert(QueryInFlight {
                    job,
                    attempt: 1,
                    started_at_ms: now,
                });
            break;
        }
        if !matched && spawned_keys.insert(request.key.clone()) {
            let policy = request.policy.unwrap_or(defaults.policy);
            let job = commands
                .spawn((
                    OperationBundle::named("vmux_query"),
                    PendingQueryFetch::<Q, K> {
                        key: request.key.clone(),
                        lane: policy.lane,
                        marker: PhantomData,
                    },
                ))
                .id();
            let spawned = commands
                .spawn((
                    Active,
                    QueryKey::<Q, K> {
                        key: request.key.clone(),
                        marker: PhantomData,
                    },
                    QuerySnapshot::<Q, V, E>::default(),
                    QueryPhase::Pending,
                    policy,
                    QueryTags {
                        tags: request.tags.clone(),
                    },
                    QueryInFlight {
                        job,
                        attempt: 1,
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

fn retry_due<Q, K, V, E>(
    mut entries: RetryEntries<Q, K, V, E>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let now = clock.unix_millis();
    for (entity, entry_key, snapshot, mut phase, policy, scheduled) in &mut entries {
        if now < scheduled.retry_at_ms {
            continue;
        }
        let job = commands
            .spawn((
                OperationBundle::named("vmux_query"),
                PendingQueryFetch::<Q, K> {
                    key: entry_key.key.clone(),
                    lane: policy.lane,
                    marker: PhantomData,
                },
            ))
            .id();
        *phase = if snapshot.data.is_some() {
            QueryPhase::Refreshing
        } else {
            QueryPhase::Pending
        };
        commands
            .entity(entity)
            .remove::<(QueryRetryAt, Deadline<QueryRetryTimer>)>()
            .insert(QueryInFlight {
                job,
                attempt: scheduled.attempt,
                started_at_ms: now,
            });
    }
}

fn collect<Q, V, E>(
    completed: CompletedQueryTasks<Q, V, E>,
    mut entries: CollectEntries<Q, V, E>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
{
    let now = clock.unix_millis();
    for (job_entity, outcome, failed) in &completed {
        let mut matched = false;
        for (entity, mut snapshot, mut phase, policy, in_flight, is_active) in &mut entries {
            if in_flight.job != job_entity {
                continue;
            }
            matched = true;
            commands.entity(entity).remove::<QueryInFlight>();
            commands.entity(job_entity).try_despawn();
            let failure = if let Some(outcome) = outcome {
                match &outcome.result {
                    Ok(value) => {
                        snapshot.data = Some(value.clone());
                        snapshot.error = None;
                        snapshot.fetched_at_ms = Some(now);
                        snapshot.revision = snapshot.revision.saturating_add(1);
                        *phase = QueryPhase::Ready;
                        None
                    }
                    Err(error) => Some(error.clone()),
                }
            } else {
                failed.map(|failed| E::from(failed.error.to_string()))
            };
            if let Some(error) = failure {
                snapshot.error = Some(error);
                if is_active && in_flight.attempt <= policy.retry_max {
                    let shift = in_flight.attempt.saturating_sub(1).min(30);
                    let factor = 1_i64.checked_shl(shift).unwrap_or(i64::MAX);
                    let base = policy.retry_base_ms.max(0);
                    let delay = base
                        .saturating_mul(factor)
                        .min(policy.retry_max_ms.max(base));
                    commands.entity(entity).insert((
                        QueryRetryAt {
                            retry_at_ms: now.saturating_add(delay),
                            attempt: in_flight.attempt.saturating_add(1),
                        },
                        Deadline::<QueryRetryTimer>::after(
                            &clock,
                            Duration::from_millis(delay as u64),
                        ),
                    ));
                    *phase = if snapshot.data.is_some() {
                        QueryPhase::Refreshing
                    } else {
                        QueryPhase::Pending
                    };
                } else {
                    *phase = QueryPhase::Error;
                }
            }
            break;
        }
        if !matched {
            commands.entity(job_entity).try_despawn();
        }
    }
}

fn evict<Q, K>(
    inactive: InactiveEntries<Q, K>,
    active_deadlines: ActiveDeadlines<Q, K>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
{
    let now = clock.unix_millis();
    for entity in &active_deadlines {
        commands
            .entity(entity)
            .remove::<(QueryGcDeadline, Deadline<QueryGcTimer>)>();
    }
    for (entity, policy, deadline, in_flight, has_retry) in &inactive {
        if has_retry {
            commands
                .entity(entity)
                .remove::<(QueryRetryAt, Deadline<QueryRetryTimer>)>();
        }
        if in_flight.is_some() {
            continue;
        }
        match deadline {
            Some(gc) if now >= gc.expires_at_ms => {
                commands.entity(entity).try_despawn();
            }
            None => {
                let gc_ms = policy.gc_ms.max(0);
                commands.entity(entity).insert((
                    QueryGcDeadline {
                        expires_at_ms: now.saturating_add(gc_ms),
                    },
                    Deadline::<QueryGcTimer>::after(&clock, Duration::from_millis(gc_ms as u64)),
                ));
            }
            Some(_) => {}
        }
    }
}
