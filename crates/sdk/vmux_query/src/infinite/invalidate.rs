use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Active, OperationBundle};
use vmux_time::Clock;

use crate::{QueryInvalidateTag, QueryPhase, QueryPolicy, QuerySet, QueryTags};

use super::types::{
    InfiniteInFlight, InfiniteInvalidate, InfinitePageDirection, InfinitePages, InfiniteQueryKey,
    PendingInfiniteFetch,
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
            (by_key::<Q, K, C, P, E>, by_tag::<Q, K, C, P, E>)
                .chain()
                .in_set(QuerySet::Invalidate),
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

type InvalidatePages<'w, 's, Q, K, C, P, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static InfiniteQueryKey<Q, K>,
        &'static mut InfinitePages<Q, P, C, E>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        Has<Active>,
        Option<&'static InfiniteInFlight>,
    ),
>;

type TagInvalidatePages<'w, 's, Q, K, C, P, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static InfiniteQueryKey<Q, K>,
        &'static QueryTags,
        &'static mut InfinitePages<Q, P, C, E>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        Has<Active>,
        Option<&'static InfiniteInFlight>,
    ),
>;

#[derive(SystemParam)]
struct InfiniteInvalidation<'w, 's> {
    clock: Res<'w, Clock>,
    commands: Commands<'w, 's>,
}

impl InfiniteInvalidation<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn apply<Q, K, C, P, E>(
        &mut self,
        entity: Entity,
        key: &K,
        pages: &mut InfinitePages<Q, P, C, E>,
        phase: &mut QueryPhase,
        policy: &QueryPolicy,
        refetch: bool,
        in_flight: Option<&InfiniteInFlight>,
        started: &mut HashSet<Entity>,
    ) where
        Q: Send + Sync + 'static,
        K: Clone + Eq + Hash + Send + Sync + 'static,
        C: Clone + Eq + Send + Sync + 'static,
        P: Clone + Send + Sync + 'static,
        E: Clone + Send + Sync + 'static,
    {
        pages.fetched_at_ms = None;
        if let Some(running) = in_flight {
            self.commands.entity(running.job).try_despawn();
        }
        if refetch && started.insert(entity) {
            let job = self
                .commands
                .spawn((
                    OperationBundle::named("vmux_query_page"),
                    PendingInfiniteFetch::<Q, K, C> {
                        key: key.clone(),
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
            self.commands.entity(entity).insert(InfiniteInFlight {
                job,
                direction: InfinitePageDirection::Initial,
                started_at_ms: self.clock.unix_millis(),
            });
        } else if in_flight.is_some() && !started.contains(&entity) {
            self.commands.entity(entity).remove::<InfiniteInFlight>();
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
    mut entries: InvalidatePages<Q, K, C, P, E>,
    mut invalidator: InfiniteInvalidation,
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
            invalidator.apply(
                entity,
                &entry_key.key,
                &mut pages,
                &mut phase,
                policy,
                request.refetch_active && is_active,
                in_flight,
                &mut started,
            );
        }
    }
}

fn by_tag<Q, K, C, P, E>(
    mut requests: MessageReader<QueryInvalidateTag>,
    mut entries: TagInvalidatePages<Q, K, C, P, E>,
    mut invalidator: InfiniteInvalidation,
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
            invalidator.apply(
                entity,
                &entry_key.key,
                &mut pages,
                &mut phase,
                policy,
                is_active,
                in_flight,
                &mut started,
            );
        }
    }
}
