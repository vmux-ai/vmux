use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Active;

use crate::{QuerySet, QuerySubscriptionManaged};

use super::types::{InfiniteFetchRequest, InfiniteQueryKey, InfiniteQuerySubscription};

#[vmux_ecs::phantom_default]
pub(super) struct InfiniteQuerySubscriptionPlugin<
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
>(PhantomData<fn() -> (Q, K)>);

impl<Q, K> Plugin for InfiniteQuerySubscriptionPlugin<Q, K>
where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            sync_subscriptions::<Q, K>.in_set(QuerySet::Invalidate),
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

type ManagedInfiniteEntries<'w, 's, Q, K> = Query<
    'w,
    's,
    (
        Entity,
        &'static InfiniteQueryKey<Q, K>,
        Has<Active>,
        Has<QuerySubscriptionManaged>,
    ),
>;

fn sync_subscriptions<Q, K>(
    all_subscriptions: Query<&InfiniteQuerySubscription<Q, K>>,
    changed_subscriptions: Query<
        &InfiniteQuerySubscription<Q, K>,
        Changed<InfiniteQuerySubscription<Q, K>>,
    >,
    entries: ManagedInfiniteEntries<Q, K>,
    mut fetch_writer: MessageWriter<InfiniteFetchRequest<Q, K>>,
    mut commands: Commands,
) where
    Q: Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
{
    let mut live_keys = HashSet::new();
    for subscription in &all_subscriptions {
        live_keys.insert(subscription.key.clone());
    }

    for subscription in &changed_subscriptions {
        fetch_writer.write(InfiniteFetchRequest {
            key: subscription.key.clone(),
            force: subscription.force,
            managed: true,
            policy: subscription.policy,
            tags: subscription.tags.clone(),
            marker: PhantomData,
        });
    }

    for (entity, entry_key, is_active, is_managed) in &entries {
        if live_keys.contains(&entry_key.key) {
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
