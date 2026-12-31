use std::collections::HashSet;

use bevy_ecs::prelude::*;
use vmux_ecs::{ActivateRequest, LastActivatedAt};
use vmux_flex::prelude::*;

use crate::event::PANE_GAP_PX;
use crate::pane::{Pane, PaneSize, PaneSplit, PaneSplitDirection, PaneSplitGapsApplied};
use crate::presentation::Retiring;
use crate::stack::Stack;

pub(super) struct CollapsePaneSibling {
    pub(super) pane: Entity,
    pub(super) parent: Entity,
    pub(super) sibling: Entity,
    pub(super) split_direction: Option<PaneSplitDirection>,
    pub(super) new_active: Entity,
    pub(super) closed: HashSet<Entity>,
}

impl Command for CollapsePaneSibling {
    type Out = ();

    fn apply(self, world: &mut World) {
        let sibling_children: Vec<Entity> = world
            .get::<Children>(self.sibling)
            .map(|c| c.iter().collect())
            .unwrap_or_default();
        for &child in &sibling_children {
            if !self.closed.contains(&child)
                && let Ok(mut entity) = world.get_entity_mut(child)
            {
                entity.insert(ChildOf(self.parent));
            }
        }
        if let Some(direction) = self.split_direction {
            if let Ok(mut sibling) = world.get_entity_mut(self.sibling) {
                sibling.remove::<ChildOf>();
                sibling.despawn();
            }
            if let Ok(mut parent) = world.get_entity_mut(self.parent) {
                parent.insert(PaneSplit { direction });
                if parent.contains::<Pane>()
                    && let Some(mut node) = parent.get_mut::<Node>()
                {
                    node.flex_direction = Direction::from(direction);
                    let _ = PaneSplitGapsApplied::from((direction, &mut *node, PANE_GAP_PX));
                }
            }
        } else {
            let flex_grow = world
                .get::<PaneSize>(self.parent)
                .map_or(1.0, |size| size.flex_grow);
            if let Ok(mut parent) = world.get_entity_mut(self.parent) {
                parent.remove::<PaneSplit>().insert(Node {
                    flex_grow,
                    flex_basis: Val::Px(0.0),
                    align_items: AlignItems::Stretch,
                    justify_content: JustifyContent::Stretch,
                    ..Default::default()
                });
            }
            if let Ok(sibling) = world.get_entity_mut(self.sibling) {
                sibling.despawn();
            }
        }
        if let Ok(pane) = world.get_entity_mut(self.pane) {
            pane.despawn();
        }
        let children: Vec<Entity> = world
            .get::<Children>(self.new_active)
            .map(|c| c.iter().collect())
            .unwrap_or_default();
        let active = (children.iter().copied().filter_map(|e| {
            (world.get::<Stack>(e).is_some() && world.get::<Retiring>(e).is_none())
                .then(|| world.get::<LastActivatedAt>(e).map(|ts| (e, *ts)))
                .flatten()
        }))
        .max_by_key(|(_, activated_at)| activated_at.0)
        .map(|(entity, _)| entity)
        .or_else(|| {
            children
                .iter()
                .copied()
                .find(|&e| world.get::<Stack>(e).is_some())
        })
        .filter(|e| !self.closed.contains(e))
        .or_else(|| {
            sibling_children
                .iter()
                .copied()
                .find(|&e| world.get::<Stack>(e).is_some() && !self.closed.contains(&e))
        });
        world.trigger(ActivateRequest {
            entity: active.unwrap_or(self.new_active),
        });
    }
}

pub(super) struct CloseAmongSiblings {
    pub(super) pane: Entity,
    pub(super) next_leaf: Entity,
    pub(super) closed: HashSet<Entity>,
}

impl Command for CloseAmongSiblings {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Ok(pane) = world.get_entity_mut(self.pane) {
            pane.despawn();
        }
        let children: Vec<Entity> = world
            .get::<Children>(self.next_leaf)
            .map(|c| c.iter().collect())
            .unwrap_or_default();
        let active = (children.iter().copied().filter_map(|e| {
            (world.get::<Stack>(e).is_some() && world.get::<Retiring>(e).is_none())
                .then(|| world.get::<LastActivatedAt>(e).map(|ts| (e, *ts)))
                .flatten()
        }))
        .max_by_key(|(_, activated_at)| activated_at.0)
        .map(|(entity, _)| entity)
        .or_else(|| {
            children
                .iter()
                .copied()
                .find(|&e| world.get::<Stack>(e).is_some())
        })
        .filter(|e| !self.closed.contains(e));
        world.trigger(ActivateRequest {
            entity: active.unwrap_or(self.next_leaf),
        });
    }
}
