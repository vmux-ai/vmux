use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, OperationBundle};
use vmux_time::{Clock, Deadline};

use crate::{QueryInvalidateTag, QueryPhase, QueryPolicy, QueryRetryTimer, QuerySet, QueryTags};

use super::types::{
    PendingQueryFetch, QueryCancelRequest, QueryInFlight, QueryInvalidate, QueryKey, QueryRetryAt,
    QuerySnapshot,
};

#[vmux_ecs::phantom_default]
pub(super) struct QueryInvalidatePlugin<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
>(
    PhantomData<fn() -> Q>,
    PhantomData<fn() -> K>,
    PhantomData<fn() -> V>,
    PhantomData<fn() -> E>,
);

impl<Q, K, V, E> Plugin for QueryInvalidatePlugin<Q, K, V, E>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        app.add_message::<QueryCancelRequest<Q, K>>()
            .add_message::<QueryInvalidate<Q, K>>()
            .add_systems(
                Update,
                (
                    by_key::<Q, K, V, E>,
                    by_tag::<Q, K, V, E>,
                    cancel::<Q, K, V, E>,
                )
                    .chain()
                    .in_set(QuerySet::Invalidate),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn by_key<Q, K, V, E>(
    mut requests: MessageReader<QueryInvalidate<Q, K>>,
    mut entries: Query<(
        Entity,
        &QueryKey<Q, K>,
        &mut QuerySnapshot<Q, V, E>,
        &mut QueryPhase,
        &QueryPolicy,
        Has<Active>,
        Option<&QueryInFlight>,
    )>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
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
            if let Some(running) = in_flight {
                commands.entity(running.job).try_despawn();
            }
            if request.refetch_active && is_active && started.insert(entity) {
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
                commands.entity(entity).insert(QueryInFlight {
                    job,
                    attempt: 1,
                    started_at_ms: clock.unix_millis(),
                });
            } else if in_flight.is_some() && !started.contains(&entity) {
                commands.entity(entity).remove::<QueryInFlight>();
                *phase = if snapshot.data.is_some() {
                    QueryPhase::Ready
                } else {
                    QueryPhase::Idle
                };
            }
        }
    }
}

fn by_tag<Q, K, V, E>(
    mut requests: MessageReader<QueryInvalidateTag>,
    mut entries: Query<(
        Entity,
        &QueryKey<Q, K>,
        &QueryTags,
        &mut QuerySnapshot<Q, V, E>,
        &mut QueryPhase,
        &QueryPolicy,
        Has<Active>,
        Option<&QueryInFlight>,
    )>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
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
            if let Some(running) = in_flight {
                commands.entity(running.job).try_despawn();
            }
            if is_active && started.insert(entity) {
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
                commands.entity(entity).insert(QueryInFlight {
                    job,
                    attempt: 1,
                    started_at_ms: clock.unix_millis(),
                });
            } else if in_flight.is_some() && !started.contains(&entity) {
                commands.entity(entity).remove::<QueryInFlight>();
                *phase = if snapshot.data.is_some() {
                    QueryPhase::Ready
                } else {
                    QueryPhase::Idle
                };
            }
        }
    }
}

fn cancel<Q, K, V, E>(
    mut requests: MessageReader<QueryCancelRequest<Q, K>>,
    mut entries: Query<(
        Entity,
        &QueryKey<Q, K>,
        &QuerySnapshot<Q, V, E>,
        &mut QueryPhase,
        Option<&QueryInFlight>,
    )>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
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
