use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Active;

use crate::{QuerySet, SubscriptionManaged};

use super::types::{CacheFetch, CacheMeta, CacheSubscription};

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
    all_subscriptions: Query<&CacheSubscription<K, V>>,
    changed_subscriptions: Query<&CacheSubscription<K, V>, Changed<CacheSubscription<K, V>>>,
    entries: Query<(Entity, &K, Has<Active>, Has<SubscriptionManaged>), With<CacheMeta<V, E>>>,
    mut fetch_writer: MessageWriter<CacheFetch<K, V>>,
    mut commands: Commands,
) {
    let mut live_keys = HashSet::new();
    for subscription in &all_subscriptions {
        live_keys.insert(subscription.key.clone());
    }
    for subscription in &changed_subscriptions {
        fetch_writer.write(CacheFetch {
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
                    .insert((Active, SubscriptionManaged));
            }
        } else if is_managed && is_active {
            commands.entity(entity).remove::<Active>();
        }
    }
}
