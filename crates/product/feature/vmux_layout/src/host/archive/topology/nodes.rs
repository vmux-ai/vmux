use std::convert::Infallible;

use bevy_ecs::prelude::*;
use bevy_reflect::prelude::*;
use vmux_contract::SplitAxis;
use vmux_ecs::Order;
use vmux_store::Save;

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

impl From<&Split> for SplitAxis {
    fn from(split: &Split) -> Self {
        match split.0 {
            PaneSplitDirection::Row => Self::Row,
            PaneSplitDirection::Column => Self::Column,
        }
    }
}

pub(super) struct OrderedChildren(pub(super) Entity);

impl Command for OrderedChildren {
    type Out = Result<Vec<Entity>, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut children = world
            .get::<Children>(self.0)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        children.sort_by_key(|child| {
            (
                world.get::<Order>(*child).map_or(u32::MAX, |order| order.0),
                child.to_bits(),
            )
        });
        Ok(children)
    }
}

pub(super) struct ValidateSlotReplacement {
    pub(super) parent: Entity,
    pub(super) order: u32,
    pub(super) node: Option<Entity>,
}

impl Command for ValidateSlotReplacement {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Ok(children) = OrderedChildren(self.parent).apply(world);
        for child in children {
            if world
                .get::<Order>(child)
                .is_some_and(|value| value.0 == self.order)
                && Some(child) != self.node
                && world.get::<Slot>(child).is_none()
            {
                return Err("archive siblings have conflicting identity or order".into());
            }
        }
        Ok(())
    }
}

pub(super) struct EnsureSlot {
    pub(super) parent: Entity,
    pub(super) order: u32,
    pub(super) weight: f32,
}

impl Command for EnsureSlot {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let children = world
            .get::<Children>(self.parent)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for child in children {
            if world
                .get::<Order>(child)
                .is_some_and(|value| value.0 == self.order)
            {
                if world
                    .get::<Weight>(child)
                    .is_some_and(|value| value.0 != self.weight)
                {
                    return Err("archive sibling weight conflicts".into());
                }
                return Ok(());
            }
        }
        world.spawn((
            Slot,
            Order(self.order),
            Weight(self.weight),
            ChildOf(self.parent),
        ));
        Ok(())
    }
}

pub(super) struct ReplaceSlot {
    pub(super) parent: Entity,
    pub(super) order: u32,
    pub(super) node: Entity,
}

impl Command for ReplaceSlot {
    type Out = ();

    fn apply(self, world: &mut World) {
        let children = world
            .get::<Children>(self.parent)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for child in children {
            if child != self.node
                && world.get::<Slot>(child).is_some()
                && world
                    .get::<Order>(child)
                    .is_some_and(|value| value.0 == self.order)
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
