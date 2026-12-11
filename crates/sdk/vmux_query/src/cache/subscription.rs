use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Active;

use crate::{QuerySet, QuerySubscriptionManaged};

use super::types::{QueryCacheFetch, QueryCacheMeta, QueryCacheSubscription};

type ManagedEntries<'w, 's, K, V, E> = Query<
    'w,
    's,
    (
        Entity,
        &'static K,
        Has<Active>,
        Has<QuerySubscriptionManaged>,
    ),
    With<QueryCacheMeta<V, E>>,
>;

#[vmux_ecs::phantom_default]
pub(super) struct QueryCacheSubscriptionPlugin<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    PhantomData<fn() -> K>,
    PhantomData<fn() -> V>,
    PhantomData<fn() -> E>,
);

impl<K, V, E> Plugin for QueryCacheSubscriptionPlugin<K, V, E>
where
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sync_entries::<K, V, E>.in_set(QuerySet::Invalidate));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn sync_entries<
    K: Component + Clone + Eq + Hash,
    V: Component + Clone,
    E: Clone + Send + Sync + 'static,
>(
    all_subscriptions: Query<&QueryCacheSubscription<K, V>>,
    changed_subscriptions: Query<
        &QueryCacheSubscription<K, V>,
        Changed<QueryCacheSubscription<K, V>>,
    >,
    entries: ManagedEntries<K, V, E>,
    mut fetch_writer: MessageWriter<QueryCacheFetch<K, V>>,
    mut commands: Commands,
) {
    let mut live_keys = HashSet::new();
    for subscription in &all_subscriptions {
        live_keys.insert(subscription.key.clone());
    }
    for subscription in &changed_subscriptions {
        fetch_writer.write(QueryCacheFetch {
            key: subscription.key.clone(),
            force: subscription.force,
            managed: true,
            policy: subscription.policy,
            tags: subscription.tags.clone(),
            marker: PhantomData,
        });
    }
    for (entity, entry_key, is_active, is_managed) in &entries {
        if live_keys.contains(entry_key) {
            if !is_active || !is_managed {
                commands
                    .entity(entity)
                    .insert((Active, QuerySubscriptionManaged));
            }
        } else if is_managed && is_active {
            commands.entity(entity).remove::<Active>();
        }
    }
}
