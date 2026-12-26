use std::hash::Hash;
use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, Operation};
use vmux_job::BlockingTaskFailed;
use vmux_time::{Clock, Deadline};

use crate::{QueryGcDeadline, QueryGcTimer, QueryPhase, QueryPolicy, QueryRetryTimer, QuerySet};

use super::types::{
    InfiniteInFlight, InfinitePageDirection, InfinitePages, InfiniteQueryKey, InfiniteRetryAt,
    InfiniteTaskOutcome,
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
        &QueryPolicy,
        &InfiniteInFlight,
        Has<Active>,
    )>,
    clock: Res<Clock>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    C: Clone + Eq + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    E: Clone + From<String> + Send + Sync + 'static,
{
    for (job_entity, outcome, failed) in &completed {
        let mut matched = false;
        for (entity, mut pages, mut phase, policy, in_flight, is_active) in &mut entries {
            if in_flight.job != job_entity {
                continue;
            }
            matched = true;
            commands.entity(entity).remove::<InfiniteInFlight>();
            commands.entity(job_entity).try_despawn();
            let failure = if let Some(outcome) = outcome {
                match &outcome.result {
                    Ok(output) => {
                        let cursor_pair = (output.prev_cursor.clone(), output.next_cursor.clone());
                        match in_flight.direction {
                            InfinitePageDirection::Initial => {
                                pages.pages = vec![output.page.clone()];
                                pages.page_cursors = vec![cursor_pair];
                                pages.total_hint = output.total_hint;
                            }
                            InfinitePageDirection::Next => {
                                pages.pages.push(output.page.clone());
                                pages.page_cursors.push(cursor_pair);
                                if let Some(cap) = pages.max_pages.map(|l| l.max(1))
                                    && pages.pages.len() > cap
                                {
                                    let excess = pages.pages.len() - cap;
                                    pages.pages.drain(..excess);
                                    pages.page_cursors.drain(..excess);
                                }
                                pages.total_hint = output.total_hint.or(pages.total_hint);
                            }
                            InfinitePageDirection::Previous => {
                                pages.pages.insert(0, output.page.clone());
                                pages.page_cursors.insert(0, cursor_pair);
                                if let Some(cap) = pages.max_pages.map(|l| l.max(1))
                                    && pages.pages.len() > cap
                                {
                                    pages.pages.truncate(cap);
                                    pages.page_cursors.truncate(cap);
                                }
                                pages.total_hint = output.total_hint.or(pages.total_hint);
                            }
                        }
                        pages.prev_cursor = pages.page_cursors.first().and_then(|(p, _)| p.clone());
                        pages.next_cursor = pages.page_cursors.last().and_then(|(_, n)| n.clone());
                        (pages.has_prev, pages.has_next) =
                            (pages.prev_cursor.is_some(), pages.next_cursor.is_some());
                        (pages.error, pages.failed_direction) = (None, None);
                        pages.fetched_at_ms = Some(clock.unix_millis());
                        pages.revision = pages.revision.saturating_add(1);
                        *phase = QueryPhase::Ready;
                        None
                    }
                    Err(error) => Some(error.clone()),
                }
            } else {
                failed.map(|failed| E::from(failed.error.to_string()))
            };
            if let Some(error) = failure {
                pages.error = Some(error);
                pages.failed_direction = Some(in_flight.direction);
                if is_active && in_flight.attempt <= policy.retry_max {
                    let base = policy.retry_base_ms.max(0);
                    let factor = 1_i64
                        .checked_shl(in_flight.attempt.saturating_sub(1).min(30))
                        .unwrap_or(i64::MAX);
                    let delay = base
                        .saturating_mul(factor)
                        .min(policy.retry_max_ms.max(base));
                    commands.entity(entity).insert((
                        InfiniteRetryAt {
                            retry_at_ms: clock.unix_millis().saturating_add(delay),
                            attempt: in_flight.attempt.saturating_add(1),
                            direction: in_flight.direction,
                        },
                        Deadline::<QueryRetryTimer>::after(
                            &clock,
                            Duration::from_millis(delay as u64),
                        ),
                    ));
                    *phase = if pages.pages.is_empty() {
                        QueryPhase::Pending
                    } else {
                        QueryPhase::Refreshing
                    };
                } else {
                    *phase = QueryPhase::Error;
                }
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
            Has<InfiniteRetryAt>,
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
    for (entity, policy, deadline, in_flight, has_retry) in &inactive {
        if has_retry {
            commands
                .entity(entity)
                .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>();
        }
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
