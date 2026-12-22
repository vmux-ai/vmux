use std::collections::HashSet;

use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
use vmux_ecs::ActivateRequest;
use vmux_flex::prelude::*;

use crate::event::PANE_GAP_PX;
use crate::pane::{Pane, PaneSize, PaneSplit};

use super::StackCloser;

#[derive(SystemParam)]
pub(super) struct PaneSiblingCollapser<'w, 's> {
    pane_sizes: Query<'w, 's, &'static PaneSize>,
    nodes: Query<'w, 's, &'static mut Node, With<Pane>>,
}

impl PaneSiblingCollapser<'_, '_> {
    pub(super) fn collapse(
        &mut self,
        pane: Entity,
        parent: Entity,
        sibling: Entity,
        closer: &StackCloser,
        closed: &HashSet<Entity>,
        commands: &mut Commands,
    ) {
        let sibling_children: Vec<Entity> = closer
            .panes
            .children(sibling)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for &child in &sibling_children {
            if !closed.contains(&child) {
                commands.entity(child).try_insert(ChildOf(parent));
            }
        }
        let new_active_pane = if closer.splits.contains(sibling) {
            self.promote_split_sibling(parent, sibling, closer, commands)
        } else {
            self.promote_leaf_sibling(parent, sibling, commands)
        };
        commands.entity(pane).try_despawn();
        let next = closer
            .first_stack_to_activate(new_active_pane)
            .filter(|entity| !closed.contains(entity))
            .or_else(|| {
                sibling_children
                    .iter()
                    .copied()
                    .find(|&entity| closer.stacks.contains(entity) && !closed.contains(&entity))
            });
        commands.trigger(ActivateRequest {
            entity: next.unwrap_or(new_active_pane),
        });
    }

    fn promote_split_sibling(
        &mut self,
        parent: Entity,
        sibling: Entity,
        closer: &StackCloser,
        commands: &mut Commands,
    ) -> Entity {
        let sibling_direction = closer
            .splits
            .get(sibling)
            .map(|split| split.direction)
            .unwrap_or_default();
        let active_pane = closer.panes.first_leaf(sibling);
        commands.entity(sibling).remove::<ChildOf>();
        commands.entity(sibling).try_despawn();
        commands.entity(parent).insert(PaneSplit {
            direction: sibling_direction,
        });
        if let Ok(mut node) = self.nodes.get_mut(parent) {
            node.flex_direction = sibling_direction.flex_direction();
            let gaps = sibling_direction.gaps(PANE_GAP_PX);
            node.column_gap = gaps.column_gap;
            node.row_gap = gaps.row_gap;
        }
        active_pane
    }

    fn promote_leaf_sibling(
        &self,
        parent: Entity,
        sibling: Entity,
        commands: &mut Commands,
    ) -> Entity {
        let flex_grow = self
            .pane_sizes
            .get(parent)
            .map(|size| size.flex_grow)
            .unwrap_or(1.0);
        commands.entity(parent).remove::<PaneSplit>();
        commands.entity(parent).insert(Node {
            flex_grow,
            flex_basis: Val::Px(0.0),
            align_items: AlignItems::Stretch,
            justify_content: JustifyContent::Stretch,
            ..default()
        });
        commands.entity(sibling).try_despawn();
        parent
    }
}
