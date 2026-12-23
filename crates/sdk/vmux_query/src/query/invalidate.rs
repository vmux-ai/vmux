use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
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

type InvalidateEntries<'w, 's, Q, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryKey<Q, K>,
        &'static mut QuerySnapshot<Q, V, E>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        Has<Active>,
        Option<&'static QueryInFlight>,
    ),
>;

type TagInvalidateEntries<'w, 's, Q, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryKey<Q, K>,
        &'static QueryTags,
        &'static mut QuerySnapshot<Q, V, E>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        Has<Active>,
        Option<&'static QueryInFlight>,
    ),
>;

type CancelEntries<'w, 's, Q, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryKey<Q, K>,
        &'static QuerySnapshot<Q, V, E>,
        &'static mut QueryPhase,
        Option<&'static QueryInFlight>,
    ),
>;

#[derive(SystemParam)]
struct QueryInvalidation<'w, 's> {
    clock: Res<'w, Clock>,
    commands: Commands<'w, 's>,
}

impl QueryInvalidation<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn apply<Q, K, V, E>(
        &mut self,
        entity: Entity,
        key: &K,
        snapshot: &mut QuerySnapshot<Q, V, E>,
        phase: &mut QueryPhase,
        policy: &QueryPolicy,
        refetch: bool,
        in_flight: Option<&QueryInFlight>,
        started: &mut HashSet<Entity>,
    ) where
        Q: Send + Sync + 'static,
        K: Clone + Eq + Hash + Send + Sync + 'static,
        V: Clone + Send + Sync + 'static,
        E: Clone + Send + Sync + 'static,
    {
        snapshot.fetched_at_ms = None;
        self.commands
            .entity(entity)
            .remove::<(QueryRetryAt, Deadline<QueryRetryTimer>)>();
        if let Some(running) = in_flight {
            self.commands.entity(running.job).try_despawn();
        }
        if refetch && started.insert(entity) {
            let job = self
                .commands
                .spawn((
                    OperationBundle::named("vmux_query"),
                    PendingQueryFetch::<Q, K> {
                        key: key.clone(),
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
            self.commands.entity(entity).insert(QueryInFlight {
                job,
                attempt: 1,
                started_at_ms: self.clock.unix_millis(),
            });
        } else if in_flight.is_some() && !started.contains(&entity) {
            self.commands.entity(entity).remove::<QueryInFlight>();
            *phase = if snapshot.data.is_some() {
                QueryPhase::Ready
            } else {
                QueryPhase::Idle
            };
        }
    }
}

fn by_key<Q, K, V, E>(
    mut requests: MessageReader<QueryInvalidate<Q, K>>,
    mut entries: InvalidateEntries<Q, K, V, E>,
    mut invalidator: QueryInvalidation,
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
            invalidator.apply(
                entity,
                &entry_key.key,
                &mut snapshot,
                &mut phase,
                policy,
                request.refetch_active && is_active,
                in_flight,
                &mut started,
            );
        }
    }
}

fn by_tag<Q, K, V, E>(
    mut requests: MessageReader<QueryInvalidateTag>,
    mut entries: TagInvalidateEntries<Q, K, V, E>,
    mut invalidator: QueryInvalidation,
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
            invalidator.apply(
                entity,
                &entry_key.key,
                &mut snapshot,
                &mut phase,
                policy,
                is_active,
                in_flight,
                &mut started,
            );
        }
    }
}

fn cancel<Q, K, V, E>(
    mut requests: MessageReader<QueryCancelRequest<Q, K>>,
    mut entries: CancelEntries<Q, K, V, E>,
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
