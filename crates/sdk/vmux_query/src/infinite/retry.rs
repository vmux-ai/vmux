use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, OperationBundle};
use vmux_time::{Clock, Deadline};

use crate::{QueryPhase, QueryPolicy, QueryRetryTimer, QuerySet};

use super::types::{
    InfiniteInFlight, InfinitePageDirection, InfinitePages, InfiniteQueryKey, InfiniteRetryAt,
    PendingInfiniteFetch, RetryInfinitePage,
};

#[vmux_ecs::phantom_default]
pub(super) struct InfiniteRetryPlugin<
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

impl<Q, K, C, P, E> Plugin for InfiniteRetryPlugin<Q, K, C, P, E>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        app.add_message::<RetryInfinitePage<Q, K>>().add_systems(
            Update,
            (failed::<Q, K, C, P, E>, due::<Q, K, C, P, E>)
                .chain()
                .in_set(QuerySet::Dispatch),
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn failed<Q, K, C, P, E>(
    mut requests: MessageReader<RetryInfinitePage<Q, K>>,
    mut entries: Query<
        (
            Entity,
            &InfiniteQueryKey<Q, K>,
            &mut InfinitePages<Q, P, C, E>,
            &mut QueryPhase,
            &QueryPolicy,
        ),
        Without<InfiniteInFlight>,
    >,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let now = clock.unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, mut pages, mut phase, policy) in &mut entries {
            if entry_key.key != request.key
                || matches!(*phase, QueryPhase::Pending | QueryPhase::Refreshing)
                || !started.insert(entity)
            {
                continue;
            }
            let direction = pages.failed_direction.unwrap_or_else(|| {
                if pages.pages.is_empty() {
                    InfinitePageDirection::Initial
                } else {
                    InfinitePageDirection::Next
                }
            });
            let cursor = match direction {
                InfinitePageDirection::Initial => Some(None),
                InfinitePageDirection::Next => pages.next_cursor.clone().map(Some),
                InfinitePageDirection::Previous => pages.prev_cursor.clone().map(Some),
            };
            let Some(cursor) = cursor else {
                continue;
            };
            pages.error = None;
            let job = commands
                .spawn((
                    OperationBundle::named("vmux_query_page"),
                    PendingInfiniteFetch::<Q, K, C> {
                        key: entry_key.key.clone(),
                        cursor,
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
            commands
                .entity(entity)
                .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>()
                .insert(InfiniteInFlight {
                    job,
                    direction,
                    attempt: 1,
                    started_at_ms: now,
                });
        }
    }
}

fn due<Q, K, C, P, E>(
    mut entries: Query<
        (
            Entity,
            &InfiniteQueryKey<Q, K>,
            &InfinitePages<Q, P, C, E>,
            &mut QueryPhase,
            &QueryPolicy,
            &InfiniteRetryAt,
        ),
        (Without<InfiniteInFlight>, With<Active>),
    >,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    let now = clock.unix_millis();
    for (entity, entry_key, pages, mut phase, policy, scheduled) in &mut entries {
        if now < scheduled.retry_at_ms {
            continue;
        }
        let cursor = match scheduled.direction {
            InfinitePageDirection::Initial => Some(None),
            InfinitePageDirection::Next => pages.next_cursor.clone().map(Some),
            InfinitePageDirection::Previous => pages.prev_cursor.clone().map(Some),
        };
        let Some(cursor) = cursor else {
            commands
                .entity(entity)
                .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>();
            continue;
        };
        let job = commands
            .spawn((
                OperationBundle::named("vmux_query_page"),
                PendingInfiniteFetch::<Q, K, C> {
                    key: entry_key.key.clone(),
                    cursor,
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
        commands
            .entity(entity)
            .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>()
            .insert(InfiniteInFlight {
                job,
                direction: scheduled.direction,
                attempt: scheduled.attempt,
                started_at_ms: now,
            });
    }
}
