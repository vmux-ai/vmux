use bevy::prelude::*;
use moonshine_save::prelude::Save;
use vmux_ecs::{Order, SplitAxis};

use crate::pane::PaneSplitDirection;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_layout::archive"]
pub(in crate::host::archive) struct Id(pub(in crate::host::archive) String);

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_layout::archive"]
pub(in crate::host::archive) struct Split(pub(in crate::host::archive) PaneSplitDirection);

impl Split {
    pub(in crate::host::archive) fn new(axis: SplitAxis) -> Self {
        match axis {
            SplitAxis::Row => Self(PaneSplitDirection::Row),
            SplitAxis::Column => Self(PaneSplitDirection::Column),
        }
    }
}

pub(in crate::host::archive) struct SplitOps<'a>(pub(in crate::host::archive) &'a Split);

impl SplitOps<'_> {
    pub(in crate::host::archive) fn axis(self) -> SplitAxis {
        match self.0.0 {
            PaneSplitDirection::Row => SplitAxis::Row,
            PaneSplitDirection::Column => SplitAxis::Column,
        }
    }
}

impl super::Materializer<'_, '_> {
    pub(super) fn ordered_children(world: &World, parent: Entity) -> Vec<Entity> {
        let mut children = world
            .get::<Children>(parent)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        children.sort_by_key(|child| {
            (
                world.get::<Order>(*child).map_or(u32::MAX, |order| order.0),
                child.to_bits(),
            )
        });
        children
    }

    pub(super) fn validate_slot_replacement(
        world: &World,
        parent: Entity,
        order: u32,
        node: Option<Entity>,
    ) -> Result<(), String> {
        for child in Self::ordered_children(world, parent) {
            if world
                .get::<Order>(child)
                .is_some_and(|value| value.0 == order)
                && Some(child) != node
                && world.get::<Slot>(child).is_none()
            {
                return Err("archive siblings have conflicting identity or order".into());
            }
        }
        Ok(())
    }

    pub(super) fn ensure_slot(
        world: &mut World,
        parent: Entity,
        order: u32,
        weight: f32,
    ) -> Result<(), String> {
        let children = world
            .get::<Children>(parent)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for child in children {
            if world
                .get::<Order>(child)
                .is_some_and(|value| value.0 == order)
            {
                if world
                    .get::<Weight>(child)
                    .is_some_and(|value| value.0 != weight)
                {
                    return Err("archive sibling weight conflicts".into());
                }
                return Ok(());
            }
        }
        world.spawn((Slot, Order(order), Weight(weight), ChildOf(parent)));
        Ok(())
    }

    pub(super) fn replace_slot(world: &mut World, parent: Entity, order: u32, node: Entity) {
        let children = world
            .get::<Children>(parent)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for child in children {
            if child != node
                && world.get::<Slot>(child).is_some()
                && world
                    .get::<Order>(child)
                    .is_some_and(|value| value.0 == order)
            {
                world.despawn(child);
            }
        }
    }
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_layout::archive"]
pub(in crate::host::archive) struct Leaf;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_layout::archive"]
pub(in crate::host::archive) struct Slot;

#[derive(Component, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_layout::archive"]
pub(in crate::host::archive) struct Weight(pub(in crate::host::archive) f32);

impl Default for Weight {
    fn default() -> Self {
        Self(1.0)
    }
}
