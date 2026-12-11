use std::collections::HashSet;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Active, OperationBundle};
use vmux_job::JobRequest;
use vmux_time::{Clock, ClockOps};

use crate::{QueryInvalidateTag, QueryPhase, QueryPolicy, QuerySet, QueryTags};

use super::types::{
    InfiniteInFlight, InfiniteInvalidate, InfinitePageDirection, InfinitePageJob, InfinitePages,
    InfiniteQueryFetch, InfiniteQueryKey,
};

#[vmux_ecs::phantom_default]
pub(super) struct InfiniteInvalidatePlugin<Q: InfiniteQueryFetch>(PhantomData<fn() -> Q>);

impl<Q: InfiniteQueryFetch> Plugin for InfiniteInvalidatePlugin<Q> {
    fn build(&self, app: &mut App) {
        app.add_message::<InfiniteInvalidate<Q>>().add_systems(
            Update,
            (by_key::<Q>, by_tag::<Q>)
                .chain()
                .in_set(QuerySet::Invalidate),
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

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

#[derive(SystemParam)]
struct InfiniteInvalidation<'w, 's> {
    clock: Res<'w, Clock>,
    commands: Commands<'w, 's>,
}

impl InfiniteInvalidation<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn apply<Q: InfiniteQueryFetch>(
        &mut self,
        entity: Entity,
        key: &Q::Key,
        pages: &mut InfinitePages<Q>,
        phase: &mut QueryPhase,
        policy: &QueryPolicy,
        refetch: bool,
        in_flight: Option<&InfiniteInFlight>,
        started: &mut HashSet<Entity>,
    ) {
        pages.fetched_at_ms = None;
        if let Some(running) = in_flight {
            self.commands.entity(running.job).try_despawn();
        }
        if refetch && started.insert(entity) {
            let job = self
                .commands
                .spawn((
                    OperationBundle::named("vmux_query_page"),
                    JobRequest(InfinitePageJob::<Q> {
                        key: key.clone(),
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
            self.commands.entity(entity).insert(InfiniteInFlight {
                job,
                direction: InfinitePageDirection::Initial,
                started_at_ms: ClockOps(&self.clock).unix_millis(),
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

fn by_key<Q: InfiniteQueryFetch>(
    mut requests: MessageReader<InfiniteInvalidate<Q>>,
    mut entries: InvalidatePages<Q>,
    mut invalidator: InfiniteInvalidation,
) {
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

fn by_tag<Q: InfiniteQueryFetch>(
    mut requests: MessageReader<QueryInvalidateTag>,
    mut entries: TagInvalidatePages<Q>,
    mut invalidator: InfiniteInvalidation,
) {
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
