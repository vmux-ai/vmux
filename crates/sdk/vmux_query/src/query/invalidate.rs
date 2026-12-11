use std::collections::HashSet;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Active, OperationBundle};
use vmux_job::JobRequest;
use vmux_time::{Clock, ClockOps, Deadline};

use crate::{QueryInvalidateTag, QueryPhase, QueryPolicy, QueryRetryTimer, QuerySet, QueryTags};

use super::types::{
    QueryCancelRequest, QueryFetch, QueryInFlight, QueryInvalidate, QueryJob, QueryKey,
    QueryRetryAt, QuerySnapshot,
};

#[vmux_ecs::phantom_default]
pub(super) struct QueryInvalidatePlugin<Q: QueryFetch>(PhantomData<fn() -> Q>);

impl<Q: QueryFetch> Plugin for QueryInvalidatePlugin<Q> {
    fn build(&self, app: &mut App) {
        app.add_message::<QueryCancelRequest<Q>>()
            .add_message::<QueryInvalidate<Q>>()
            .add_systems(
                Update,
                (by_key::<Q>, by_tag::<Q>, cancel::<Q>)
                    .chain()
                    .in_set(QuerySet::Invalidate),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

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

#[derive(SystemParam)]
struct QueryInvalidation<'w, 's> {
    clock: Res<'w, Clock>,
    commands: Commands<'w, 's>,
}

impl QueryInvalidation<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn apply<Q: QueryFetch>(
        &mut self,
        entity: Entity,
        key: &Q::Key,
        snapshot: &mut QuerySnapshot<Q>,
        phase: &mut QueryPhase,
        policy: &QueryPolicy,
        refetch: bool,
        in_flight: Option<&QueryInFlight>,
        started: &mut HashSet<Entity>,
    ) {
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
                    JobRequest(QueryJob::<Q> {
                        key: key.clone(),
                        lane: policy.lane,
                    }),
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
                started_at_ms: ClockOps(&self.clock).unix_millis(),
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

fn by_key<Q: QueryFetch>(
    mut requests: MessageReader<QueryInvalidate<Q>>,
    mut entries: InvalidateEntries<Q>,
    mut invalidator: QueryInvalidation,
) {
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

fn by_tag<Q: QueryFetch>(
    mut requests: MessageReader<QueryInvalidateTag>,
    mut entries: TagInvalidateEntries<Q>,
    mut invalidator: QueryInvalidation,
) {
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
