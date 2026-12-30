use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, AsyncIoTask, AsyncIoTaskPlugin, AsyncIoTaskSet, TaskError};
use vmux_time::{Clock, Deadline};

use crate::{
    GcDeadline, InvalidateTag, Phase, Policy, QueryGcTimer, QueryRetryTimer, QueryRuntimePlugin,
    QuerySet, RetryAt, SubscriptionManaged, Tags,
};

use super::collect::QueryCacheCollectPlugin;
use super::subscription::QueryCacheSubscriptionPlugin;
use super::types::{CacheCancel, CacheFetch, CacheInvalidate, CacheMeta, FetchPending};

#[vmux_ecs::phantom_default]
#[vmux_ecs::plugin(requires(QueryRuntimePlugin), non_unique, configure)]
pub struct QueryCachePlugin<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + From<String> + Send + Sync + 'static = String,
>(
    PhantomData<fn() -> K>,
    PhantomData<fn() -> V>,
    PhantomData<fn() -> E>,
);

impl<K, V, E> QueryCachePlugin<K, V, E>
where
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + From<String> + Send + Sync + 'static,
{
    fn configure(&self, app: &mut App) {
        if app.world().contains_resource::<RegisteredCache<K, V, E>>() {
            return;
        }
        app.insert_resource(RegisteredCache::<K, V, E>(
            PhantomData,
            PhantomData,
            PhantomData,
        ))
        .add_plugins((
            AsyncIoTaskPlugin::<V, E>::default(),
            QueryCacheSubscriptionPlugin::<K, V, E>::default(),
            QueryCacheCollectPlugin::<K, V, E>::default(),
        ))
        .add_message::<CacheFetch<K, V>>()
        .add_message::<CacheCancel<K, V>>()
        .add_message::<CacheInvalidate<K, V>>()
        .configure_sets(
            Update,
            AsyncIoTaskSet::of::<V, E>()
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
        );
    }
}

#[derive(Resource)]
struct RegisteredCache<K, V, E>(
    PhantomData<fn() -> K>,
    PhantomData<fn() -> V>,
    PhantomData<fn() -> E>,
);

fn invalidate<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    mut requests: MessageReader<CacheInvalidate<K, V>>,
    mut entries: Query<(
        Entity,
        &K,
        &mut CacheMeta<V, E>,
        &mut Phase,
        Has<V>,
        Has<Active>,
        Has<FetchPending<V>>,
    )>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = clock.unix_millis();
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
                .remove::<(RetryAt, Deadline<QueryRetryTimer>)>();
            if request.refetch_active && is_active && !is_pending && started.insert(entity) {
                *phase = if has_value {
                    Phase::Refreshing
                } else {
                    Phase::Pending
                };
                commands.entity(entity).insert(FetchPending::<V> {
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
    mut requests: MessageReader<InvalidateTag>,
    mut entries: Query<
        (
            Entity,
            &Tags,
            &mut CacheMeta<V, E>,
            &mut Phase,
            Has<V>,
            Has<Active>,
            Has<FetchPending<V>>,
        ),
        With<K>,
    >,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = clock.unix_millis();
    let mut started = HashSet::new();
    for request in requests.read() {
        for (entity, tags, mut meta, mut phase, has_value, is_active, is_pending) in &mut entries {
            if !tags.tags.iter().any(|tag| tag == &request.tag) {
                continue;
            }
            meta.fetched_at_ms = None;
            commands
                .entity(entity)
                .remove::<(RetryAt, Deadline<QueryRetryTimer>)>();
            if is_active && !is_pending && started.insert(entity) {
                *phase = if has_value {
                    Phase::Refreshing
                } else {
                    Phase::Pending
                };
                commands.entity(entity).insert(FetchPending::<V> {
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
    mut requests: MessageReader<CacheCancel<K, V>>,
    mut entries: Query<(Entity, &K, &mut Phase, Has<V>), With<CacheMeta<V, E>>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        for (entity, entry_key, mut phase, has_value) in &mut entries {
            if entry_key != &request.key {
                continue;
            }
            commands.entity(entity).remove::<(
                FetchPending<V>,
                AsyncIoTask<V, E>,
                TaskError<V, E>,
                RetryAt,
                Deadline<QueryRetryTimer>,
            )>();
            *phase = if has_value { Phase::Ready } else { Phase::Idle };
        }
    }
}

fn dispatch<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    mut requests: MessageReader<CacheFetch<K, V>>,
    mut entries: Query<(
        Entity,
        &K,
        &CacheMeta<V, E>,
        &mut Phase,
        &mut Policy,
        &mut Tags,
        Has<V>,
        Has<FetchPending<V>>,
    )>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = clock.unix_millis();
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
                .remove::<(GcDeadline, Deadline<QueryGcTimer>)>();
            if request.managed {
                commands
                    .entity(entity)
                    .insert((Active, SubscriptionManaged));
            }
            let fresh = meta
                .fetched_at_ms
                .is_some_and(|fetched_at| now.saturating_sub(fetched_at) < policy.stale_ms);
            if (!request.force && (is_pending || fresh)) || !dispatched.insert(entity) {
                break;
            }
            *phase = if has_value {
                Phase::Refreshing
            } else {
                Phase::Pending
            };
            commands
                .entity(entity)
                .remove::<(
                    FetchPending<V>,
                    AsyncIoTask<V, E>,
                    TaskError<V, E>,
                    RetryAt,
                    Deadline<QueryRetryTimer>,
                )>()
                .insert(FetchPending::<V> {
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
                    CacheMeta::<V, E>::default(),
                    Phase::Pending,
                    request.policy.unwrap_or_default(),
                    Tags {
                        tags: request.tags.clone(),
                    },
                    FetchPending::<V> {
                        attempt: 1,
                        started_at_ms: now,
                        marker: PhantomData,
                    },
                ))
                .id();
            if request.managed {
                commands.entity(spawned).insert(SubscriptionManaged);
            }
        }
    }
}

fn retry_due<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    mut entries: Query<
        (Entity, &mut Phase, &RetryAt, Has<V>),
        (With<K>, With<CacheMeta<V, E>>, Without<FetchPending<V>>),
    >,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = clock.unix_millis();
    for (entity, mut phase, scheduled, has_value) in &mut entries {
        if now < scheduled.retry_at_ms {
            continue;
        }
        *phase = if has_value {
            Phase::Refreshing
        } else {
            Phase::Pending
        };
        commands
            .entity(entity)
            .remove::<(RetryAt, Deadline<QueryRetryTimer>)>()
            .insert(FetchPending::<V> {
                attempt: scheduled.attempt,
                started_at_ms: now,
                marker: PhantomData,
            });
    }
}
