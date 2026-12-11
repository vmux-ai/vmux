use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, IoTask, IoTaskPlugin, IoTaskSet, TaskError};
use vmux_time::{Clock, ClockOps, Deadline};

use crate::{
    QueryGcDeadline, QueryGcTimer, QueryInvalidateTag, QueryPhase, QueryPolicy, QueryRetryAt,
    QueryRetryTimer, QueryRuntimePlugin, QuerySet, QuerySubscriptionManaged, QueryTags,
};

use super::collect::{evict, resolve_errors, resolve_values};
use super::subscription::QueryCacheSubscriptionPlugin;
use super::types::{
    QueryCacheCancel, QueryCacheFetch, QueryCacheInvalidate, QueryCacheMeta, QueryFetchPending,
};

#[vmux_ecs::phantom_default]
pub struct QueryCachePlugin<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + From<String> + Send + Sync + 'static = String,
>(
    PhantomData<fn() -> K>,
    PhantomData<fn() -> V>,
    PhantomData<fn() -> E>,
);

impl<K, V, E> Plugin for QueryCachePlugin<K, V, E>
where
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + From<String> + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<QueryRuntimePlugin>() {
            app.add_plugins(QueryRuntimePlugin);
        }
        if app.world().contains_resource::<RegisteredCache<K, V, E>>() {
            return;
        }
        app.insert_resource(RegisteredCache::<K, V, E>(
            PhantomData,
            PhantomData,
            PhantomData,
        ))
        .add_plugins((
            IoTaskPlugin::<(V,), E>::default(),
            QueryCacheSubscriptionPlugin::<K, V, E>::default(),
        ))
        .add_message::<QueryCacheFetch<K, V>>()
        .add_message::<QueryCacheCancel<K, V>>()
        .add_message::<QueryCacheInvalidate<K, V>>()
        .configure_sets(
            Update,
            IoTaskSet::of::<V, E>()
                .after(QuerySet::Dispatch)
                .before(QuerySet::Collect),
        )
        .add_systems(
            Update,
            (
                invalidate::<K, V, E>,
                invalidate_by_tag::<K, V, E>,
                cancel::<K, V, E>,
            )
                .chain()
                .in_set(QuerySet::Invalidate),
        )
        .add_systems(
            Update,
            (dispatch::<K, V, E>, retry_due::<K, V, E>)
                .chain()
                .in_set(QuerySet::Dispatch),
        )
        .add_systems(
            Update,
            (resolve_values::<K, V, E>, resolve_errors::<K, V, E>).in_set(QuerySet::Collect),
        )
        .add_systems(Update, evict::<K, V, E>.in_set(QuerySet::Evict));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Resource)]
struct RegisteredCache<K, V, E>(
    PhantomData<fn() -> K>,
    PhantomData<fn() -> V>,
    PhantomData<fn() -> E>,
);

type InvalidateEntries<'w, 's, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static K,
        &'static mut QueryCacheMeta<V, E>,
        &'static mut QueryPhase,
        Has<V>,
        Has<Active>,
        Has<QueryFetchPending<V>>,
    ),
>;

type TagInvalidateEntries<'w, 's, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryTags,
        &'static mut QueryCacheMeta<V, E>,
        &'static mut QueryPhase,
        Has<V>,
        Has<Active>,
        Has<QueryFetchPending<V>>,
    ),
    With<K>,
>;

type CancelEntries<'w, 's, K, V, E> = Query<
    'w,
    's,
    (Entity, &'static K, &'static mut QueryPhase, Has<V>),
    With<QueryCacheMeta<V, E>>,
>;

type DispatchEntries<'w, 's, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static K,
        &'static QueryCacheMeta<V, E>,
        &'static mut QueryPhase,
        &'static mut QueryPolicy,
        &'static mut QueryTags,
        Has<V>,
        Has<QueryFetchPending<V>>,
    ),
>;

type RetryEntries<'w, 's, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut QueryPhase,
        &'static QueryRetryAt,
        Has<V>,
    ),
    (
        With<K>,
        With<QueryCacheMeta<V, E>>,
        Without<QueryFetchPending<V>>,
    ),
>;

fn invalidate<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    mut requests: MessageReader<QueryCacheInvalidate<K, V>>,
    mut entries: InvalidateEntries<K, V, E>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, entry_key, mut meta, mut phase, has_value, is_active, is_pending) in
            &mut entries
        {
            if request
                .key
                .as_ref()
                .is_some_and(|target| target != entry_key)
            {
                continue;
            }
            meta.fetched_at_ms = None;
            commands
                .entity(entity)
                .remove::<(QueryRetryAt, Deadline<QueryRetryTimer>)>();
            if request.refetch_active && is_active && !is_pending && started.insert(entity) {
                *phase = if has_value {
                    QueryPhase::Refreshing
                } else {
                    QueryPhase::Pending
                };
                commands.entity(entity).insert(QueryFetchPending::<V> {
                    attempt: 1,
                    started_at_ms: now,
                    marker: PhantomData,
                });
            }
        }
    }
}

fn invalidate_by_tag<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    mut requests: MessageReader<QueryInvalidateTag>,
    mut entries: TagInvalidateEntries<K, V, E>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, tags, mut meta, mut phase, has_value, is_active, is_pending) in &mut entries {
            if !tags.tags.iter().any(|tag| tag == &request.tag) {
                continue;
            }
            meta.fetched_at_ms = None;
            commands
                .entity(entity)
                .remove::<(QueryRetryAt, Deadline<QueryRetryTimer>)>();
            if is_active && !is_pending && started.insert(entity) {
                *phase = if has_value {
                    QueryPhase::Refreshing
                } else {
                    QueryPhase::Pending
                };
                commands.entity(entity).insert(QueryFetchPending::<V> {
                    attempt: 1,
                    started_at_ms: now,
                    marker: PhantomData,
                });
            }
        }
    }
}

fn cancel<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    mut requests: MessageReader<QueryCacheCancel<K, V>>,
    mut entries: CancelEntries<K, V, E>,
    mut commands: Commands,
) {
    for request in requests.read() {
        for (entity, entry_key, mut phase, has_value) in &mut entries {
            if entry_key != &request.key {
                continue;
            }
            commands.entity(entity).remove::<(
                QueryFetchPending<V>,
                IoTask<V, E>,
                TaskError<V, E>,
                QueryRetryAt,
                Deadline<QueryRetryTimer>,
            )>();
            *phase = if has_value {
                QueryPhase::Ready
            } else {
                QueryPhase::Idle
            };
        }
    }
}

fn dispatch<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    mut requests: MessageReader<QueryCacheFetch<K, V>>,
    mut entries: DispatchEntries<K, V, E>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    let (mut spawned_keys, mut dispatched) = (HashSet::<K>::new(), HashSet::<Entity>::new());
    for request in requests.read() {
        let mut matched = false;
        for (entity, entry_key, meta, mut phase, mut policy, mut tags, has_value, is_pending) in
            &mut entries
        {
            if entry_key != &request.key {
                continue;
            }
            matched = true;
            if let Some(override_policy) = request.policy {
                *policy = override_policy;
            }
            if !request.tags.is_empty() {
                tags.tags = request.tags.clone();
            }
            commands
                .entity(entity)
                .remove::<(QueryGcDeadline, Deadline<QueryGcTimer>)>();
            if request.managed {
                commands
                    .entity(entity)
                    .insert((Active, QuerySubscriptionManaged));
            }
            let fresh = meta
                .fetched_at_ms
                .is_some_and(|fetched_at| now.saturating_sub(fetched_at) < policy.stale_ms);
            if (!request.force && (is_pending || fresh)) || !dispatched.insert(entity) {
                break;
            }
            *phase = if has_value {
                QueryPhase::Refreshing
            } else {
                QueryPhase::Pending
            };
            commands
                .entity(entity)
                .remove::<(
                    QueryFetchPending<V>,
                    IoTask<V, E>,
                    TaskError<V, E>,
                    QueryRetryAt,
                    Deadline<QueryRetryTimer>,
                )>()
                .insert(QueryFetchPending::<V> {
                    attempt: 1,
                    started_at_ms: now,
                    marker: PhantomData,
                });
            break;
        }
        if !matched && spawned_keys.insert(request.key.clone()) {
            let spawned = commands
                .spawn((
                    Active,
                    request.key.clone(),
                    QueryCacheMeta::<V, E>::default(),
                    QueryPhase::Pending,
                    request.policy.unwrap_or_default(),
                    QueryTags {
                        tags: request.tags.clone(),
                    },
                    QueryFetchPending::<V> {
                        attempt: 1,
                        started_at_ms: now,
                        marker: PhantomData,
                    },
                ))
                .id();
            if request.managed {
                commands.entity(spawned).insert(QuerySubscriptionManaged);
            }
        }
    }
}

fn retry_due<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    mut entries: RetryEntries<K, V, E>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    for (entity, mut phase, scheduled, has_value) in &mut entries {
        if now < scheduled.retry_at_ms {
            continue;
        }
        *phase = if has_value {
            QueryPhase::Refreshing
        } else {
            QueryPhase::Pending
        };
        commands
            .entity(entity)
            .remove::<(QueryRetryAt, Deadline<QueryRetryTimer>)>()
            .insert(QueryFetchPending::<V> {
                attempt: scheduled.attempt,
                started_at_ms: now,
                marker: PhantomData,
            });
    }
}
