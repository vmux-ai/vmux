use std::collections::HashSet;
use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, OperationBundle};
use vmux_job::{JobPlugin, JobReady, JobRequest, JobResult};
use vmux_time::{Clock, ClockOps, Deadline};

use crate::{
    QueryGcDeadline, QueryGcTimer, QueryInvalidateTag, QueryPhase, QueryPolicy, QueryRuntimePlugin,
    QuerySet, QuerySubscriptionManaged, QueryTags,
};

use super::subscription::InfiniteQuerySubscriptionPlugin;
use super::types::{
    FetchNextPage, FetchPreviousPage, InfiniteFetchRequest, InfiniteInFlight, InfiniteInvalidate,
    InfinitePageDirection, InfinitePageJob, InfinitePages, InfiniteQueryFetch, InfiniteQueryKey,
};

#[vmux_ecs::phantom_default]
pub struct InfiniteQueryPlugin<Q: InfiniteQueryFetch>(PhantomData<fn() -> Q>);

impl<Q: InfiniteQueryFetch> Plugin for InfiniteQueryPlugin<Q> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<QueryRuntimePlugin>() {
            app.add_plugins(QueryRuntimePlugin);
        }
        if app
            .world()
            .contains_resource::<RegisteredInfiniteQuery<Q>>()
        {
            return;
        }
        app.insert_resource(RegisteredInfiniteQuery::<Q>(PhantomData))
            .add_plugins((
                JobPlugin::<InfinitePageJob<Q>>::default(),
                InfiniteQuerySubscriptionPlugin::<Q>::default(),
            ))
            .add_message::<InfiniteFetchRequest<Q>>()
            .add_message::<FetchNextPage<Q>>()
            .add_message::<FetchPreviousPage<Q>>()
            .add_message::<InfiniteInvalidate<Q>>()
            .add_systems(
                Update,
                (invalidate::<Q>, invalidate_by_tag::<Q>)
                    .chain()
                    .in_set(QuerySet::Invalidate),
            )
            .add_systems(
                Update,
                (dispatch_initial::<Q>, fetch_next::<Q>, fetch_previous::<Q>)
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
struct RegisteredInfiniteQuery<Q: InfiniteQueryFetch>(PhantomData<fn() -> Q>);

type InvalidatePages<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static InfiniteQueryKey<Q>,
        &'static mut InfinitePages<Q>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        Has<Active>,
        Option<&'static InfiniteInFlight>,
    ),
>;

type TagInvalidatePages<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static InfiniteQueryKey<Q>,
        &'static QueryTags,
        &'static mut InfinitePages<Q>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        Has<Active>,
        Option<&'static InfiniteInFlight>,
    ),
>;

type DispatchPages<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static InfiniteQueryKey<Q>,
        &'static InfinitePages<Q>,
        &'static mut QueryPhase,
        &'static mut QueryPolicy,
        &'static mut QueryTags,
        Option<&'static InfiniteInFlight>,
    ),
>;

type IdlePages<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static InfiniteQueryKey<Q>,
        &'static InfinitePages<Q>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
    ),
    Without<InfiniteInFlight>,
>;

type CollectPages<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut InfinitePages<Q>,
        &'static mut QueryPhase,
        &'static InfiniteInFlight,
    ),
>;

type InactivePages<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryPolicy,
        Option<&'static QueryGcDeadline>,
        Option<&'static InfiniteInFlight>,
    ),
    (With<InfiniteQueryKey<Q>>, Without<Active>),
>;

type ActivePageDeadlines<'w, 's, Q> = Query<
    'w,
    's,
    Entity,
    (
        With<InfiniteQueryKey<Q>>,
        With<Active>,
        With<QueryGcDeadline>,
    ),
>;

fn invalidate<Q: InfiniteQueryFetch>(
    mut requests: MessageReader<InfiniteInvalidate<Q>>,
    mut entries: InvalidatePages<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, mut pages, mut phase, policy, is_active, in_flight) in &mut entries
        {
            if request.key.as_ref().is_some_and(|t| t != &entry_key.key) {
                continue;
            }
            pages.fetched_at_ms = None;
            if request.refetch_active && is_active && in_flight.is_none() && started.insert(entity)
            {
                let job = commands
                    .spawn((
                        OperationBundle::named("vmux_query_page"),
                        JobRequest(InfinitePageJob::<Q> {
                            key: entry_key.key.clone(),
                            cursor: None,
                            lane: policy.lane,
                        }),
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
            }
        }
    }
}

fn invalidate_by_tag<Q: InfiniteQueryFetch>(
    mut requests: MessageReader<QueryInvalidateTag>,
    mut entries: TagInvalidatePages<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, tags, mut pages, mut phase, policy, is_active, in_flight) in
            &mut entries
        {
            if !tags.tags.iter().any(|tag| tag == &request.tag) {
                continue;
            }
            pages.fetched_at_ms = None;
            if is_active && in_flight.is_none() && started.insert(entity) {
                let job = commands
                    .spawn((
                        OperationBundle::named("vmux_query_page"),
                        JobRequest(InfinitePageJob::<Q> {
                            key: entry_key.key.clone(),
                            cursor: None,
                            lane: policy.lane,
                        }),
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
            }
        }
    }
}

fn dispatch_initial<Q: InfiniteQueryFetch>(
    mut requests: MessageReader<InfiniteFetchRequest<Q>>,
    mut entries: DispatchPages<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    let (mut spawned_keys, mut dispatched) = (HashSet::<Q::Key>::new(), HashSet::<Entity>::new());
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
                    JobRequest(InfinitePageJob::<Q> {
                        key: request.key.clone(),
                        cursor: None,
                        lane: policy.lane,
                    }),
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
            let policy = request.policy.unwrap_or_else(Q::policy);
            let tags = if request.tags.is_empty() {
                Q::tags(&request.key)
            } else {
                request.tags.clone()
            };
            let job = commands
                .spawn((
                    OperationBundle::named("vmux_query_page"),
                    JobRequest(InfinitePageJob::<Q> {
                        key: request.key.clone(),
                        cursor: None,
                        lane: policy.lane,
                    }),
                ))
                .id();
            let spawned = commands
                .spawn((
                    Active,
                    InfiniteQueryKey::<Q> {
                        key: request.key.clone(),
                        marker: PhantomData,
                    },
                    InfinitePages::<Q>::default(),
                    QueryPhase::Pending,
                    policy,
                    QueryTags { tags },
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

fn fetch_next<Q: InfiniteQueryFetch>(
    mut requests: MessageReader<FetchNextPage<Q>>,
    mut entries: IdlePages<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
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
                    JobRequest(InfinitePageJob::<Q> {
                        key: entry_key.key.clone(),
                        cursor: Some(cursor),
                        lane: policy.lane,
                    }),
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

fn fetch_previous<Q: InfiniteQueryFetch>(
    mut requests: MessageReader<FetchPreviousPage<Q>>,
    mut entries: IdlePages<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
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
                    JobRequest(InfinitePageJob::<Q> {
                        key: entry_key.key.clone(),
                        cursor: Some(cursor),
                        lane: policy.lane,
                    }),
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

fn collect<Q: InfiniteQueryFetch>(
    mut ready: MessageReader<JobReady<InfinitePageJob<Q>>>,
    results: Query<&JobResult<InfinitePageJob<Q>>>,
    mut entries: CollectPages<Q>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    for event in ready.read() {
        let Ok(result) = results.get(event.entity) else {
            continue;
        };
        let mut matched = false;
        for (entity, mut pages, mut phase, in_flight) in &mut entries {
            if in_flight.job != event.entity {
                continue;
            }
            matched = true;
            commands.entity(entity).remove::<InfiniteInFlight>();
            commands.entity(event.entity).try_despawn();
            match &result.0 {
                Ok(Ok(output)) => {
                    match in_flight.direction {
                        InfinitePageDirection::Initial => {
                            pages.pages.clear();
                            pages.pages.push(output.page.clone());
                            pages.next_cursor = output.next_cursor.clone();
                            pages.prev_cursor = output.prev_cursor.clone();
                            pages.has_next = pages.next_cursor.is_some();
                            pages.has_prev = pages.prev_cursor.is_some();
                        }
                        InfinitePageDirection::Next => {
                            pages.pages.push(output.page.clone());
                            pages.next_cursor = output.next_cursor.clone();
                            pages.has_next = pages.next_cursor.is_some();
                        }
                        InfinitePageDirection::Previous => {
                            pages.pages.insert(0, output.page.clone());
                            pages.prev_cursor = output.prev_cursor.clone();
                            pages.has_prev = pages.prev_cursor.is_some();
                        }
                    }
                    pages.error = None;
                    pages.fetched_at_ms = Some(now);
                    pages.revision = pages.revision.saturating_add(1);
                    *phase = QueryPhase::Ready;
                }
                Ok(Err(error)) => {
                    pages.error = Some(error.clone());
                    *phase = QueryPhase::Error;
                }
                Err(message) => {
                    pages.error = Some(Q::Error::from(message.clone()));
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

fn evict<Q: InfiniteQueryFetch>(
    inactive: InactivePages<Q>,
    active_deadlines: ActivePageDeadlines<Q>,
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
