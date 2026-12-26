use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, OperationBundle};
use vmux_time::{Clock, Deadline};

use crate::{QueryInvalidateTag, QueryPhase, QueryPolicy, QueryRetryTimer, QuerySet, QueryTags};

use super::types::{
    InfiniteCancelRequest, InfiniteInFlight, InfiniteInvalidate, InfinitePageDirection,
    InfinitePages, InfiniteQueryKey, InfiniteRetryAt, PendingInfiniteFetch,
};

#[vmux_ecs::phantom_default]
pub(super) struct InfiniteInvalidatePlugin<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
>(
    PhantomData<fn() -> Q>,
    PhantomData<fn() -> K>,
    PhantomData<fn() -> C>,
    PhantomData<fn() -> P>,
    PhantomData<fn() -> E>,
);

impl<Q, K, C, P, E> Plugin for InfiniteInvalidatePlugin<Q, K, C, P, E>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        app.add_message::<InfiniteInvalidate<Q, K>>().add_systems(
            Update,
            (
                cancel::<Q, K, C, P, E>,
                by_key::<Q, K, C, P, E>,
                by_tag::<Q, K, C, P, E>,
            )
                .chain()
                .in_set(QuerySet::Invalidate),
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn cancel<Q, K, C, P, E>(
    mut requests: MessageReader<InfiniteCancelRequest<Q, K>>,
    mut entries: Query<(
        Entity,
        &InfiniteQueryKey<Q, K>,
        &InfinitePages<Q, P, C, E>,
        &mut QueryPhase,
        Option<&InfiniteInFlight>,
    )>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    for request in requests.read() {
        for (entity, entry_key, pages, mut phase, in_flight) in &mut entries {
            if entry_key.key != request.key {
                continue;
            }
            if let Some(running) = in_flight {
                commands.entity(running.job).try_despawn();
                commands.entity(entity).remove::<InfiniteInFlight>();
            }
            commands
                .entity(entity)
                .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>();
            *phase = if pages.pages.is_empty() {
                QueryPhase::Idle
            } else {
                QueryPhase::Ready
            };
        }
    }
}

fn by_key<Q, K, C, P, E>(
    mut requests: MessageReader<InfiniteInvalidate<Q, K>>,
    mut entries: Query<(
        Entity,
        &InfiniteQueryKey<Q, K>,
        &mut InfinitePages<Q, P, C, E>,
        &mut QueryPhase,
        &QueryPolicy,
        Has<Active>,
        Option<&InfiniteInFlight>,
    )>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, mut pages, mut phase, policy, is_active, in_flight) in &mut entries
        {
            if request.key.as_ref().is_some_and(|t| t != &entry_key.key) {
                continue;
            }
            pages.fetched_at_ms = None;
            pages.failed_direction = None;
            commands
                .entity(entity)
                .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>();
            if let Some(running) = in_flight {
                commands.entity(running.job).try_despawn();
            }
            if request.refetch_active && is_active && started.insert(entity) {
                let job = commands
                    .spawn((
                        OperationBundle::named("vmux_query_page"),
                        PendingInfiniteFetch::<Q, K, C> {
                            key: entry_key.key.clone(),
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
                    attempt: 1,
                    started_at_ms: clock.unix_millis(),
                });
            } else if in_flight.is_some() && !started.contains(&entity) {
                commands.entity(entity).remove::<InfiniteInFlight>();
                *phase = if pages.pages.is_empty() {
                    QueryPhase::Idle
                } else {
                    QueryPhase::Ready
                };
            }
        }
    }
}

fn by_tag<Q, K, C, P, E>(
    mut requests: MessageReader<QueryInvalidateTag>,
    mut entries: Query<(
        Entity,
        &InfiniteQueryKey<Q, K>,
        &QueryTags,
        &mut InfinitePages<Q, P, C, E>,
        &mut QueryPhase,
        &QueryPolicy,
        Has<Active>,
        Option<&InfiniteInFlight>,
    )>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, tags, mut pages, mut phase, policy, is_active, in_flight) in
            &mut entries
        {
            if !tags.tags.iter().any(|tag| tag == &request.tag) {
                continue;
            }
            pages.fetched_at_ms = None;
            pages.failed_direction = None;
            commands
                .entity(entity)
                .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>();
            if let Some(running) = in_flight {
                commands.entity(running.job).try_despawn();
            }
            if is_active && started.insert(entity) {
                let job = commands
                    .spawn((
                        OperationBundle::named("vmux_query_page"),
                        PendingInfiniteFetch::<Q, K, C> {
                            key: entry_key.key.clone(),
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
                    attempt: 1,
                    started_at_ms: clock.unix_millis(),
                });
            } else if in_flight.is_some() && !started.contains(&entity) {
                commands.entity(entity).remove::<InfiniteInFlight>();
                *phase = if pages.pages.is_empty() {
                    QueryPhase::Idle
                } else {
                    QueryPhase::Ready
                };
            }
        }
    }
}
