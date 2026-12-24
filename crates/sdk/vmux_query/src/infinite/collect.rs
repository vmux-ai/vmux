use std::hash::Hash;
use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, Operation};
use vmux_job::BlockingTaskFailed;
use vmux_time::{Clock, Deadline};

use crate::{QueryGcDeadline, QueryGcTimer, QueryPhase, QueryPolicy, QuerySet};

use super::types::{
    InfiniteInFlight, InfinitePageDirection, InfinitePages, InfiniteQueryKey, InfiniteTaskOutcome,
};

#[vmux_ecs::phantom_default]
pub(super) struct InfiniteCollectPlugin<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
>(
    PhantomData<fn() -> Q>,
    PhantomData<fn() -> K>,
    PhantomData<fn() -> C>,
    PhantomData<fn() -> P>,
    PhantomData<fn() -> E>,
);

impl<Q, K, C, P, E> Plugin for InfiniteCollectPlugin<Q, K, C, P, E>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        app.add_systems(Update, collect::<Q, C, P, E>.in_set(QuerySet::Collect))
            .add_systems(Update, evict::<Q, K>.in_set(QuerySet::Evict));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn collect<Q, C, P, E>(
    completed: Query<
        (
            Entity,
            Option<&InfiniteTaskOutcome<Q, P, C, E>>,
            Option<&BlockingTaskFailed<InfiniteTaskOutcome<Q, P, C, E>>>,
        ),
        (
            With<Operation>,
            Or<(
                With<InfiniteTaskOutcome<Q, P, C, E>>,
                With<BlockingTaskFailed<InfiniteTaskOutcome<Q, P, C, E>>>,
            )>,
        ),
    >,
    mut entries: Query<(
        Entity,
        &mut InfinitePages<Q, P, C, E>,
        &mut QueryPhase,
        &InfiniteInFlight,
    )>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
{
    let now = clock.unix_millis();
    for (job_entity, outcome, failed) in &completed {
        let mut matched = false;
        for (entity, mut pages, mut phase, in_flight) in &mut entries {
            if in_flight.job != job_entity {
                continue;
            }
            matched = true;
            commands.entity(entity).remove::<InfiniteInFlight>();
            commands.entity(job_entity).try_despawn();
            if let Some(outcome) = outcome {
                match &outcome.result {
                    Ok(output) => {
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
                    Err(error) => {
                        pages.error = Some(error.clone());
                        *phase = QueryPhase::Error;
                    }
                }
            } else if let Some(failed) = failed {
                pages.error = Some(E::from(failed.error.to_string()));
                *phase = QueryPhase::Error;
            }
            break;
        }
        if !matched {
            commands.entity(job_entity).try_despawn();
        }
    }
}

fn evict<Q, K>(
    inactive: Query<
        (
            Entity,
            &QueryPolicy,
            Option<&QueryGcDeadline>,
            Option<&InfiniteInFlight>,
        ),
        (With<InfiniteQueryKey<Q, K>>, Without<Active>),
    >,
    active_deadlines: Query<
        Entity,
        (
            With<InfiniteQueryKey<Q, K>>,
            With<Active>,
            With<QueryGcDeadline>,
        ),
    >,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
{
    let now = clock.unix_millis();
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
