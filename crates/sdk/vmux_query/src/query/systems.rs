use std::collections::HashSet;
use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, OperationBundle};
use vmux_job::{JobPlugin, JobReady, JobRequest, JobResult};
use vmux_time::{Clock, ClockOps, Deadline};

use crate::{
    QueryGcTimer, QueryInvalidateTag, QueryPhase, QueryPolicy, QueryRetryTimer, QueryRuntimePlugin,
    QuerySet, QueryTags,
};

use super::subscription::QuerySubscriptionPlugin;
use super::types::{
    QueryCancelRequest, QueryFetch, QueryFetchRequest, QueryGcDeadline, QueryInFlight,
    QueryInvalidate, QueryJob, QueryKey, QueryRetryAt, QuerySnapshot, QuerySubscriptionManaged,
};

#[vmux_ecs::phantom_default]
pub struct QueryPlugin<Q: QueryFetch>(PhantomData<fn() -> Q>);

impl<Q: QueryFetch> Plugin for QueryPlugin<Q> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<QueryRuntimePlugin>() {
            app.add_plugins(QueryRuntimePlugin);
        }
        if app.world().contains_resource::<RegisteredQuery<Q>>() {
            return;
        }
        app.insert_resource(RegisteredQuery::<Q>(PhantomData))
            .add_plugins((
                JobPlugin::<QueryJob<Q>>::default(),
                QuerySubscriptionPlugin::<Q>::default(),
            ))
            .add_message::<QueryFetchRequest<Q>>()
            .add_message::<QueryCancelRequest<Q>>()
            .add_message::<QueryInvalidate<Q>>()
            .add_systems(
                Update,
                (invalidate::<Q>, invalidate_by_tag::<Q>, cancel::<Q>)
                    .chain()
                    .in_set(QuerySet::Invalidate),
            )
            .add_systems(
                Update,
                (dispatch::<Q>, retry_due::<Q>)
                    .chain()
                    .in_set(QuerySet::Dispatch),
            )
            .add_systems(Update, collect::<Q>.in_set(QuerySet::Collect))
            .add_systems(Update, evict::<Q>.in_set(QuerySet::Evict));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Resource)]
struct RegisteredQuery<Q: QueryFetch>(PhantomData<fn() -> Q>);

type InvalidateEntries<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryKey<Q>,
        &'static mut QuerySnapshot<Q>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        Has<Active>,
        Option<&'static QueryInFlight>,
    ),
>;

type TagInvalidateEntries<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryKey<Q>,
        &'static QueryTags,
        &'static mut QuerySnapshot<Q>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        Has<Active>,
        Option<&'static QueryInFlight>,
    ),
>;

type CancelEntries<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryKey<Q>,
        &'static QuerySnapshot<Q>,
        &'static mut QueryPhase,
        Option<&'static QueryInFlight>,
    ),
>;

type DispatchEntries<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryKey<Q>,
        &'static QuerySnapshot<Q>,
        &'static mut QueryPhase,
        &'static mut QueryPolicy,
        &'static mut QueryTags,
        Option<&'static QueryInFlight>,
    ),
>;

type RetryEntries<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryKey<Q>,
        &'static QuerySnapshot<Q>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        &'static QueryRetryAt,
    ),
    Without<QueryInFlight>,
>;

type CollectEntries<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut QuerySnapshot<Q>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        &'static QueryInFlight,
    ),
>;

type InactiveEntries<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryPolicy,
        Option<&'static QueryGcDeadline>,
        Option<&'static QueryInFlight>,
    ),
    (With<QueryKey<Q>>, Without<Active>),
>;

type ActiveDeadlines<'w, 's, Q> =
    Query<'w, 's, Entity, (With<QueryKey<Q>>, With<Active>, With<QueryGcDeadline>)>;

fn invalidate<Q: QueryFetch>(
    mut requests: MessageReader<QueryInvalidate<Q>>,
    mut entries: InvalidateEntries<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, mut snapshot, mut phase, policy, is_active, in_flight) in
            &mut entries
        {
            if request.key.as_ref().is_some_and(|t| t != &entry_key.key) {
                continue;
            }
            snapshot.fetched_at_ms = None;
            commands
                .entity(entity)
                .remove::<(QueryRetryAt, Deadline<QueryRetryTimer>)>();
            if request.refetch_active && is_active && in_flight.is_none() && started.insert(entity)
            {
                let job = commands
                    .spawn((
                        OperationBundle::named("vmux_query"),
                        JobRequest(QueryJob::<Q> {
                            key: entry_key.key.clone(),
                            lane: policy.lane,
                        }),
                    ))
                    .id();
                *phase = if snapshot.data.is_some() {
                    QueryPhase::Refreshing
                } else {
                    QueryPhase::Pending
                };
                commands.entity(entity).insert(QueryInFlight {
                    job,
                    attempt: 1,
                    started_at_ms: now,
                });
            }
        }
    }
}

fn invalidate_by_tag<Q: QueryFetch>(
    mut requests: MessageReader<QueryInvalidateTag>,
    mut entries: TagInvalidateEntries<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, tags, mut snapshot, mut phase, policy, is_active, in_flight) in
            &mut entries
        {
            if !tags.tags.iter().any(|tag| tag == &request.tag) {
                continue;
            }
            snapshot.fetched_at_ms = None;
            commands
                .entity(entity)
                .remove::<(QueryRetryAt, Deadline<QueryRetryTimer>)>();
            if is_active && in_flight.is_none() && started.insert(entity) {
                let job = commands
                    .spawn((
                        OperationBundle::named("vmux_query"),
                        JobRequest(QueryJob::<Q> {
                            key: entry_key.key.clone(),
                            lane: policy.lane,
                        }),
                    ))
                    .id();
                *phase = if snapshot.data.is_some() {
                    QueryPhase::Refreshing
                } else {
                    QueryPhase::Pending
                };
                commands.entity(entity).insert(QueryInFlight {
                    job,
                    attempt: 1,
                    started_at_ms: now,
                });
            }
        }
    }
}

fn cancel<Q: QueryFetch>(
    mut requests: MessageReader<QueryCancelRequest<Q>>,
    mut entries: CancelEntries<Q>,
    mut commands: Commands,
) {
    for request in requests.read() {
        for (entity, entry_key, snapshot, mut phase, in_flight) in &mut entries {
            if entry_key.key != request.key {
                continue;
            }
            if let Some(running) = in_flight {
                commands.entity(running.job).try_despawn();
                commands.entity(entity).remove::<QueryInFlight>();
            }
            commands
                .entity(entity)
                .remove::<(QueryRetryAt, Deadline<QueryRetryTimer>)>();
            *phase = if snapshot.data.is_some() {
                QueryPhase::Ready
            } else {
                QueryPhase::Idle
            };
        }
    }
}

fn dispatch<Q: QueryFetch>(
    mut requests: MessageReader<QueryFetchRequest<Q>>,
    mut entries: DispatchEntries<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    let (mut spawned_keys, mut dispatched) = (HashSet::<Q::Key>::new(), HashSet::<Entity>::new());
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
                    JobRequest(QueryJob::<Q> {
                        key: request.key.clone(),
                        lane: policy.lane,
                    }),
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
            let policy = request.policy.unwrap_or_else(Q::policy);
            let tags = if request.tags.is_empty() {
                Q::tags(&request.key)
            } else {
                request.tags.clone()
            };
            let job = commands
                .spawn((
                    OperationBundle::named("vmux_query"),
                    JobRequest(QueryJob::<Q> {
                        key: request.key.clone(),
                        lane: policy.lane,
                    }),
                ))
                .id();
            let spawned = commands
                .spawn((
                    Active,
                    QueryKey::<Q> {
                        key: request.key.clone(),
                        marker: PhantomData,
                    },
                    QuerySnapshot::<Q>::default(),
                    QueryPhase::Pending,
                    policy,
                    QueryTags { tags },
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

fn retry_due<Q: QueryFetch>(
    mut entries: RetryEntries<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    for (entity, entry_key, snapshot, mut phase, policy, scheduled) in &mut entries {
        if now < scheduled.retry_at_ms {
            continue;
        }
        let job = commands
            .spawn((
                OperationBundle::named("vmux_query"),
                JobRequest(QueryJob::<Q> {
                    key: entry_key.key.clone(),
                    lane: policy.lane,
                }),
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

fn collect<Q: QueryFetch>(
    mut ready: MessageReader<JobReady<QueryJob<Q>>>,
    results: Query<&JobResult<QueryJob<Q>>>,
    mut entries: CollectEntries<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    for event in ready.read() {
        let Ok(result) = results.get(event.entity) else {
            continue;
        };
        let mut matched = false;
        for (entity, mut snapshot, mut phase, policy, in_flight) in &mut entries {
            if in_flight.job != event.entity {
                continue;
            }
            matched = true;
            commands.entity(entity).remove::<QueryInFlight>();
            commands.entity(event.entity).try_despawn();
            let failure = match &result.0 {
                Ok(Ok(value)) => {
                    snapshot.data = Some(value.clone());
                    snapshot.error = None;
                    snapshot.fetched_at_ms = Some(now);
                    snapshot.revision = snapshot.revision.saturating_add(1);
                    *phase = QueryPhase::Ready;
                    None
                }
                Ok(Err(error)) => Some(error.clone()),
                Err(message) => Some(Q::Error::from(message.clone())),
            };
            if let Some(error) = failure {
                snapshot.error = Some(error);
                if in_flight.attempt <= policy.retry_max {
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
            commands.entity(event.entity).try_despawn();
        }
    }
}

fn evict<Q: QueryFetch>(
    inactive: InactiveEntries<Q>,
    active_deadlines: ActiveDeadlines<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    for entity in &active_deadlines {
        commands
            .entity(entity)
            .remove::<(QueryGcDeadline, Deadline<QueryGcTimer>)>();
    }
    for (entity, policy, deadline, in_flight) in &inactive {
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
