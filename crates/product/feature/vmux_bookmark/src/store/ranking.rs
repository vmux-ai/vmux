use super::OfferedBookmarkDefaults;
use super::bootstrap::{
    BookmarkUrlKey, ClaimedPin, LEGACY_PIN_ORDER_REVISION, PIN_ORDER_REVISION, PublishPins, Seeding,
};
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use std::collections::{HashMap, HashSet};
use vmux_contract::{BookmarkOrder, Pin};
use vmux_ecs::PageMetadata;

pub(super) struct BookmarkRankingPlugin;

impl Plugin for BookmarkRankingPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(order_legacy).add_observer(order_vm);
    }
}

#[derive(EntityEvent)]
pub(super) struct OrderLegacy {
    #[event_target]
    pub(super) entity: Entity,
}

#[derive(EntityEvent)]
struct OrderVm {
    #[event_target]
    entity: Entity,
}

fn order_legacy(
    trigger: On<OrderLegacy>,
    mut roots: Query<&mut Seeding>,
    claims: Query<(Entity, &PageMetadata, &ClaimedPin)>,
    pins: Query<(Entity, &PageMetadata, &BookmarkOrder), With<Pin>>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok(mut state) = roots.get_mut(entity) else {
        return;
    };
    if state.pin_revision < LEGACY_PIN_ORDER_REVISION {
        let mut pinned = HashSet::new();
        for (_, metadata, _) in &pins {
            pinned.insert(String::from(BookmarkUrlKey(metadata.url.as_str())));
        }
        for (_, metadata, claim) in &claims {
            if claim.0 == entity {
                pinned.insert(String::from(BookmarkUrlKey(metadata.url.as_str())));
            }
        }
        let mut default_orders = HashMap::new();
        for url in &state.urls {
            let key = String::from(BookmarkUrlKey(url.as_str()));
            if pinned.contains(&key) && !default_orders.contains_key(&key) {
                default_orders.insert(key, default_orders.len() as u32);
            }
        }
        let mut custom = Vec::new();
        for (pin, metadata, order) in &pins {
            let key = String::from(BookmarkUrlKey(metadata.url.as_str()));
            match default_orders.get(&key) {
                Some(order) => {
                    commands.entity(pin).insert(BookmarkOrder(*order));
                }
                None => custom.push((pin, order.0)),
            }
        }
        for (pin, metadata, claim) in &claims {
            if claim.0 != entity {
                continue;
            }
            if let Some(order) =
                default_orders.get(&String::from(BookmarkUrlKey(metadata.url.as_str())))
            {
                commands.entity(pin).insert(BookmarkOrder(*order));
            }
        }
        custom.sort_by_key(|(pin, order)| (*order, pin.to_bits()));
        let mut order = default_orders.len() as u32;
        for (pin, _) in custom {
            commands.entity(pin).insert(BookmarkOrder(order));
            order = order.saturating_add(1);
        }
        state.changed = true;
    }
    commands.trigger(OrderVm { entity });
}

fn order_vm(
    trigger: On<OrderVm>,
    mut roots: Query<&mut Seeding>,
    claims: Query<(Entity, &PageMetadata, &BookmarkOrder, &ClaimedPin)>,
    pins: Query<(Entity, &PageMetadata, &BookmarkOrder), With<Pin>>,
    mut offered: Single<&mut OfferedBookmarkDefaults>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Ok(mut state) = roots.get_mut(entity) else {
        return;
    };
    if state.pin_revision < PIN_ORDER_REVISION {
        if state.pin_revision >= LEGACY_PIN_ORDER_REVISION {
            let mut pin_entries = Vec::new();
            for (pin, metadata, order) in &pins {
                pin_entries.push((
                    pin,
                    String::from(BookmarkUrlKey(metadata.url.as_str())),
                    order.0,
                    false,
                ));
            }
            let mut claimed = HashMap::new();
            for (pin, metadata, order, claim) in &claims {
                if claim.0 == entity {
                    claimed.insert(
                        String::from(BookmarkUrlKey(metadata.url.as_str())),
                        (pin, order.0),
                    );
                }
            }
            let mut seen = HashSet::new();
            for url in &state.urls {
                let key = String::from(BookmarkUrlKey(url.as_str()));
                if !seen.insert(key.clone()) {
                    continue;
                }
                if let Some((pin, order)) = claimed.get(&key) {
                    pin_entries.push((*pin, key, *order, true));
                }
            }
            pin_entries.sort_by_key(|(pin, _, order, claimed)| {
                (
                    *order,
                    if *claimed {
                        Entity::PLACEHOLDER.to_bits()
                    } else {
                        pin.to_bits()
                    },
                )
            });
            let vm = String::from(BookmarkUrlKey("vmux://vm/"));
            let simulator = String::from(BookmarkUrlKey("vmux://simulator/"));
            if let (Some(vm), Some(simulator)) = (
                pin_entries.iter().position(|(_, key, _, _)| *key == vm),
                pin_entries
                    .iter()
                    .position(|(_, key, _, _)| *key == simulator),
            ) && vm != simulator + 1
            {
                let pin = pin_entries.remove(vm);
                let simulator = if vm < simulator {
                    simulator - 1
                } else {
                    simulator
                };
                pin_entries.insert(simulator + 1, pin);
                for (order, (pin, _, previous, claimed)) in pin_entries.into_iter().enumerate() {
                    let order = order as u32;
                    if claimed || previous != order {
                        commands.entity(pin).insert(BookmarkOrder(order));
                    }
                }
            }
        }
        offered.pin_order_revision = PIN_ORDER_REVISION;
        state.changed = true;
    }
    commands.trigger(PublishPins { entity });
}
