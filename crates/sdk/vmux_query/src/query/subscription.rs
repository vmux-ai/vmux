use std::collections::HashSet;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Active;

use crate::QuerySet;

use super::types::{
    QueryFetch, QueryFetchRequest, QueryKey, QuerySubscription, QuerySubscriptionManaged,
};

#[vmux_ecs::phantom_default]
pub(super) struct QuerySubscriptionPlugin<Q: QueryFetch>(PhantomData<fn() -> Q>);

impl<Q: QueryFetch> Plugin for QuerySubscriptionPlugin<Q> {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sync_subscriptions::<Q>.in_set(QuerySet::Invalidate));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

type ManagedEntries<'w, 's, Q> = Query<
    'w,
    's,
    (
        Entity,
        &'static QueryKey<Q>,
        Has<Active>,
        Has<QuerySubscriptionManaged>,
    ),
>;

fn sync_subscriptions<Q: QueryFetch>(
    all_subscriptions: Query<&QuerySubscription<Q>>,
    changed_subscriptions: Query<&QuerySubscription<Q>, Changed<QuerySubscription<Q>>>,
    entries: ManagedEntries<Q>,
    mut fetch_writer: MessageWriter<QueryFetchRequest<Q>>,
    mut commands: Commands,
) {
    let mut live_keys = HashSet::new();
    for subscription in &all_subscriptions {
        live_keys.insert(subscription.key.clone());
    }

    for subscription in &changed_subscriptions {
        fetch_writer.write(QueryFetchRequest {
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
