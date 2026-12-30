use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_math::prelude::*;
use vmux_api::open_target::PaneDirection;
use vmux_flex::prelude::*;

use super::super::{PaneSplit, PaneSplitDirection};
use super::{PaneSize, RESIZE_STEP};

pub(super) struct ApplyPaneResize {
    pub(super) active: Entity,
    pub(super) direction: Option<PaneDirection>,
}

impl Command for ApplyPaneResize {
    type Out = ();

    fn apply(self, world: &mut World) {
        let updates: Vec<(Entity, f32)> = match self.direction {
            None => {
                let Some(parent) = world.get::<ChildOf>(self.active).map(Relationship::get) else {
                    return;
                };
                if world.get::<PaneSplit>(parent).is_none() {
                    return;
                }
                let Some(children) = world.get::<Children>(parent) else {
                    return;
                };
                children.iter().map(|child| (child, 1.0)).collect()
            }
            Some(direction) => {
                let axis = match direction {
                    PaneDirection::Left | PaneDirection::Right => PaneSplitDirection::Row,
                    PaneDirection::Top | PaneDirection::Bottom => PaneSplitDirection::Column,
                };
                let after = matches!(direction, PaneDirection::Right | PaneDirection::Bottom);
                let (mut child, mut parent) = (self.active, None);
                for _ in 0..10 {
                    let Some(candidate) = world.get::<ChildOf>(child).map(Relationship::get) else {
                        break;
                    };
                    if world
                        .get::<PaneSplit>(candidate)
                        .is_some_and(|split| split.direction == axis)
                    {
                        parent = Some(candidate);
                        break;
                    }
                    child = candidate;
                }
                let Some(parent) = parent else { return };
                let Some(siblings) = world.get::<Children>(parent) else {
                    return;
                };
                let siblings: Vec<Entity> = siblings.iter().collect();
                let Some(index) = siblings.iter().position(|e| *e == child) else {
                    return;
                };
                let sibling = if after {
                    siblings.get(index + 1).copied()
                } else {
                    index.checked_sub(1).and_then(|i| siblings.get(i).copied())
                };
                let Some(sibling) = sibling else { return };
                let size = world
                    .get::<ComputedNode>(parent)
                    .map_or(Vec2::ZERO, |l| l.size);
                let len = match axis {
                    PaneSplitDirection::Row => size.x,
                    PaneSplitDirection::Column => size.y,
                };
                let pane_grow = world.get::<Node>(child).map_or(1.0, |n| n.flex_grow);
                let sib_grow = world.get::<Node>(sibling).map_or(1.0, |n| n.flex_grow);
                let total = pane_grow + sib_grow;
                let (delta, min) = (RESIZE_STEP * total, 60.0 / len.max(1.0) * total);
                let (mut p, mut s) = ((pane_grow + delta).max(min), (sib_grow - delta).max(min));
                let adj = p + s;
                if adj > 0.0 {
                    (p, s) = (p / adj * total, s / adj * total);
                }
                vec![(child, p), (sibling, s)]
            }
        };
        for (entity, grow) in updates {
            if let Some(mut node) = world.get_mut::<Node>(entity) {
                node.flex_grow = grow;
            }
            if let Some(mut size) = world.get_mut::<PaneSize>(entity) {
                size.flex_grow = grow;
            }
        }
    }
}
