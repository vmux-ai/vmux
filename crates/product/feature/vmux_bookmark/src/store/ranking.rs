use super::bootstrap::{BookmarkSeed, ClaimedPin, PublishPins, Seeding};
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use std::collections::{HashMap, HashSet};
use vmux_ecs::{BookmarkOrder, PageMetadata};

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
    mut seed: BookmarkSeed,
) {
    let entity = trigger.event().entity;
    let Ok(mut state) = roots.get_mut(entity) else {
        return;
    };
    if state.pin_revision < BookmarkSeed::LEGACY_PIN_ORDER_REVISION {
        let mut pinned = HashSet::new();
        for (_, metadata, _) in &seed.pins {
            pinned.insert(BookmarkSeed::key(&metadata.url));
        }
        for (_, metadata, claim) in &claims {
            if claim.0 == entity {
                pinned.insert(BookmarkSeed::key(&metadata.url));
            }
        }
        let mut default_orders = HashMap::new();
        for url in &state.settings.urls {
            let key = BookmarkSeed::key(url);
            if pinned.contains(&key) && !default_orders.contains_key(&key) {
                default_orders.insert(key, default_orders.len() as u32);
            }
        }
        let mut custom = Vec::new();
        for (pin, metadata, order) in &seed.pins {
            let key = BookmarkSeed::key(&metadata.url);
            match default_orders.get(&key) {
                Some(order) => {
                    seed.commands.entity(pin).insert(BookmarkOrder(*order));
                }
                None => custom.push((pin, order.0)),
            }
        }
        for (pin, metadata, claim) in &claims {
            if claim.0 != entity {
                continue;
            }
            if let Some(order) = default_orders.get(&BookmarkSeed::key(&metadata.url)) {
                seed.commands.entity(pin).insert(BookmarkOrder(*order));
            }
        }
        custom.sort_by_key(|(pin, order)| (*order, pin.to_bits()));
        let mut order = default_orders.len() as u32;
        for (pin, _) in custom {
            seed.commands.entity(pin).insert(BookmarkOrder(order));
            order = order.saturating_add(1);
        }
        state.changed = true;
    }
    seed.commands.trigger(OrderVm { entity });
}

fn order_vm(
    trigger: On<OrderVm>,
    mut roots: Query<&mut Seeding>,
    claims: Query<(Entity, &PageMetadata, &BookmarkOrder, &ClaimedPin)>,
    mut seed: BookmarkSeed,
) {
    let entity = trigger.event().entity;
    let Ok(mut state) = roots.get_mut(entity) else {
        return;
    };
    if state.pin_revision < BookmarkSeed::PIN_ORDER_REVISION {
        if state.pin_revision >= BookmarkSeed::LEGACY_PIN_ORDER_REVISION {
            let mut pins = Vec::new();
            for (pin, metadata, order) in &seed.pins {
                pins.push((pin, BookmarkSeed::key(&metadata.url), order.0, false));
            }
            let mut claimed = HashMap::new();
            for (pin, metadata, order, claim) in &claims {
                if claim.0 == entity {
                    claimed.insert(BookmarkSeed::key(&metadata.url), (pin, order.0));
                }
            }
            let mut seen = HashSet::new();
            for url in &state.settings.urls {
                let key = BookmarkSeed::key(url);
                if !seen.insert(key.clone()) {
                    continue;
                }
                if let Some((pin, order)) = claimed.get(&key) {
                    pins.push((*pin, key, *order, true));
                }
            }
            pins.sort_by_key(|(pin, _, order, claimed)| {
                (
                    *order,
                    if *claimed {
                        Entity::PLACEHOLDER.to_bits()
                    } else {
                        pin.to_bits()
                    },
                )
            });
            let vm = BookmarkSeed::key("vmux://vm/");
            let simulator = BookmarkSeed::key("vmux://simulator/");
            if let (Some(vm), Some(simulator)) = (
                pins.iter().position(|(_, key, _, _)| *key == vm),
                pins.iter().position(|(_, key, _, _)| *key == simulator),
            ) && vm != simulator + 1
            {
                let pin = pins.remove(vm);
                let simulator = if vm < simulator {
                    simulator - 1
                } else {
                    simulator
                };
                pins.insert(simulator + 1, pin);
                for (order, (pin, _, previous, claimed)) in pins.into_iter().enumerate() {
                    let order = order as u32;
                    if claimed || previous != order {
                        seed.commands.entity(pin).insert(BookmarkOrder(order));
                    }
                }
            }
        }
        seed.offered.pin_order_revision = BookmarkSeed::PIN_ORDER_REVISION;
        state.changed = true;
    }
    seed.commands.trigger(PublishPins { entity });
}
