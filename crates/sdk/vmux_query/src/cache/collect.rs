use std::hash::Hash;
use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, IoTask, TaskError};
use vmux_time::{Clock, ClockOps, Deadline};

use crate::{
    QueryGcDeadline, QueryGcTimer, QueryPhase, QueryPolicy, QueryRetryAt, QueryRetryTimer, QuerySet,
};

use super::types::{QueryCacheMeta, QueryFetchPending};

#[vmux_ecs::phantom_default]
pub(super) struct QueryCacheCollectPlugin<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + From<String> + Send + Sync + 'static,
>(
    PhantomData<fn() -> K>,
    PhantomData<fn() -> V>,
    PhantomData<fn() -> E>,
);

impl<K, V, E> Plugin for QueryCacheCollectPlugin<K, V, E>
where
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + From<String> + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (resolve_values::<K, V, E>, resolve_errors::<K, V, E>).in_set(QuerySet::Collect),
        )
        .add_systems(Update, evict::<K, V, E>.in_set(QuerySet::Evict));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

type ValueEntries<'w, 's, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut QueryCacheMeta<V, E>,
        &'static mut QueryPhase,
    ),
    (
        With<K>,
        With<QueryFetchPending<V>>,
        Changed<V>,
        Without<IoTask<V, E>>,
    ),
>;

type ErrorEntries<'w, 's, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static TaskError<V, E>,
        &'static mut QueryCacheMeta<V, E>,
        &'static mut QueryPhase,
        &'static QueryPolicy,
        &'static QueryFetchPending<V>,
        Has<V>,
    ),
    (With<K>, Without<IoTask<V, E>>),
>;

type InactiveEntries<'w, 's, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryPolicy,
        Option<&'static QueryGcDeadline>,
        Has<QueryFetchPending<V>>,
    ),
    (With<K>, With<QueryCacheMeta<V, E>>, Without<Active>),
>;

type ActiveDeadlines<'w, 's, K, V, E> = Query<
    'w,
    's,
    Entity,
    (
        With<K>,
        With<QueryCacheMeta<V, E>>,
        With<Active>,
        With<QueryGcDeadline>,
    ),
>;

fn resolve_values<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    mut entries: ValueEntries<K, V, E>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    for (entity, mut meta, mut phase) in &mut entries {
        meta.error = None;
        meta.fetched_at_ms = Some(now);
        meta.revision = meta.revision.saturating_add(1);
        *phase = QueryPhase::Ready;
        commands
            .entity(entity)
            .remove::<(QueryFetchPending<V>, TaskError<V, E>)>();
    }
}

fn resolve_errors<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + From<String> + Send + Sync + 'static,
>(
    mut entries: ErrorEntries<K, V, E>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    for (entity, task_error, mut meta, mut phase, policy, pending, has_value) in &mut entries {
        let error = task_error
            .error()
            .cloned()
            .unwrap_or_else(|| E::from("asynchronous task panicked".to_string()));
        meta.error = Some(error);
        commands
            .entity(entity)
            .remove::<(QueryFetchPending<V>, TaskError<V, E>)>();
        if pending.attempt <= policy.retry_max {
            let shift = pending.attempt.saturating_sub(1).min(30);
            let factor = 1_i64.checked_shl(shift).unwrap_or(i64::MAX);
            let base = policy.retry_base_ms.max(0);
            let delay = base
                .saturating_mul(factor)
                .min(policy.retry_max_ms.max(base));
            commands.entity(entity).insert((
                QueryRetryAt {
                    retry_at_ms: now.saturating_add(delay),
                    attempt: pending.attempt.saturating_add(1),
                },
                Deadline::<QueryRetryTimer>::after(&clock, Duration::from_millis(delay as u64)),
            ));
            *phase = if has_value {
                QueryPhase::Refreshing
            } else {
                QueryPhase::Pending
            };
        } else {
            *phase = QueryPhase::Error;
        }
    }
}

fn evict<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    inactive: InactiveEntries<K, V, E>,
    active_deadlines: ActiveDeadlines<K, V, E>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    for entity in &active_deadlines {
        commands
            .entity(entity)
            .remove::<(QueryGcDeadline, Deadline<QueryGcTimer>)>();
    }
    for (entity, policy, deadline, is_pending) in &inactive {
        if is_pending {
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
