use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, OperationBundle};
use vmux_time::{Clock, Deadline};

use crate::{InvalidateTag, Phase, Policy, QueryRetryTimer, QuerySet, Tags};

use super::types::{
    CancelRequest, InFlight, Invalidate, Key, PendingQueryFetch, RetryAt, Snapshot,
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
        app.add_message::<CancelRequest<Q, K>>()
            .add_message::<Invalidate<Q, K>>()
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
    mut requests: MessageReader<Invalidate<Q, K>>,
    mut entries: Query<(
        Entity,
        &Key<Q, K>,
        &mut Snapshot<Q, V, E>,
        &mut Phase,
        &Policy,
        Has<Active>,
        Option<&InFlight>,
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
                .remove::<(RetryAt, Deadline<QueryRetryTimer>)>();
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
                    Phase::Refreshing
                } else {
                    Phase::Pending
                };
                commands.entity(entity).insert(InFlight {
                    job,
                    attempt: 1,
                    started_at_ms: clock.unix_millis(),
                });
            } else if in_flight.is_some() && !started.contains(&entity) {
                commands.entity(entity).remove::<InFlight>();
                *phase = if snapshot.data.is_some() {
                    Phase::Ready
                } else {
                    Phase::Idle
                };
            }
        }
    }
}

fn by_tag<Q, K, V, E>(
    mut requests: MessageReader<InvalidateTag>,
    mut entries: Query<(
        Entity,
        &Key<Q, K>,
        &Tags,
        &mut Snapshot<Q, V, E>,
        &mut Phase,
        &Policy,
        Has<Active>,
        Option<&InFlight>,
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
                .remove::<(RetryAt, Deadline<QueryRetryTimer>)>();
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
                    Phase::Refreshing
                } else {
                    Phase::Pending
                };
                commands.entity(entity).insert(InFlight {
                    job,
                    attempt: 1,
                    started_at_ms: clock.unix_millis(),
                });
            } else if in_flight.is_some() && !started.contains(&entity) {
                commands.entity(entity).remove::<InFlight>();
                *phase = if snapshot.data.is_some() {
                    Phase::Ready
                } else {
                    Phase::Idle
                };
            }
        }
    }
}

fn cancel<Q, K, V, E>(
    mut requests: MessageReader<CancelRequest<Q, K>>,
    mut entries: Query<(
        Entity,
        &Key<Q, K>,
        &Snapshot<Q, V, E>,
        &mut Phase,
        Option<&InFlight>,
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
                commands.entity(entity).remove::<InFlight>();
            }
            commands
                .entity(entity)
                .remove::<(RetryAt, Deadline<QueryRetryTimer>)>();
            *phase = if snapshot.data.is_some() {
                Phase::Ready
            } else {
                Phase::Idle
            };
        }
    }
}
