use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Active;
use vmux_time::Deadline;

use crate::{QueryPhase, QueryRetryTimer, QuerySet, QuerySubscriptionManaged};

use super::types::{
    InfiniteFetchRequest, InfiniteInFlight, InfiniteQueryKey, InfiniteQuerySubscription,
    InfiniteRetryAt,
};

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

fn sync_subscriptions<Q, K>(
    all_subscriptions: Query<&InfiniteQuerySubscription<Q, K>>,
    changed_subscriptions: Query<
        &InfiniteQuerySubscription<Q, K>,
        Changed<InfiniteQuerySubscription<Q, K>>,
    >,
    mut entries: Query<(
        Entity,
        &InfiniteQueryKey<Q, K>,
        &mut QueryPhase,
        Option<&InfiniteInFlight>,
        Has<InfiniteRetryAt>,
        Has<Active>,
        Has<QuerySubscriptionManaged>,
    )>,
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
            max_pages: subscription.max_pages,
            tags: subscription.tags.clone(),
            marker: PhantomData,
        });
    }

    for (entity, entry_key, mut phase, in_flight, has_retry, is_active, is_managed) in &mut entries
    {
        if live_keys.contains(&entry_key.key) {
            if !is_active || !is_managed {
                commands
                    .entity(entity)
                    .insert((Active, QuerySubscriptionManaged));
            }
        } else if is_managed {
            if is_active {
                commands.entity(entity).remove::<Active>();
            }
            if let Some(running) = in_flight {
                commands.entity(running.job).try_despawn();
                commands.entity(entity).remove::<InfiniteInFlight>();
                *phase = match *phase {
                    QueryPhase::Pending => QueryPhase::Idle,
                    QueryPhase::Refreshing => QueryPhase::Ready,
                    other => other,
                };
            }
            if has_retry {
                commands
                    .entity(entity)
                    .remove::<(InfiniteRetryAt, Deadline<QueryRetryTimer>)>();
            }
        }
    }
}
