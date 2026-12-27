use std::collections::HashSet;

use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands, SystemParam};
use vmux_ecs::{ActivateRequest, LastActivatedAt};
use vmux_flex::prelude::*;

use crate::event::PANE_GAP_PX;
use crate::pane::{Pane, PaneSize, PaneSplit};

use super::StackCloser;

#[derive(SystemParam)]
pub(super) struct PaneSiblingCollapser<'w, 's> {
    pane_sizes: Query<'w, 's, &'static PaneSize>,
    nodes: Query<'w, 's, &'static mut Node, With<Pane>>,
    pane_ts: Query<'w, 's, (Entity, &'static LastActivatedAt), With<Pane>>,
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
        let new_active_pane = if let Ok(split) = closer.splits.get(sibling) {
            let direction = split.direction;
            let active_pane = closer.panes.first_leaf(sibling);
            commands.entity(sibling).remove::<ChildOf>().try_despawn();
            commands.entity(parent).insert(PaneSplit { direction });
            if let Ok(mut node) = self.nodes.get_mut(parent) {
                node.flex_direction = direction.flex_direction();
                let gaps = direction.gaps(PANE_GAP_PX);
                node.column_gap = gaps.column_gap;
                node.row_gap = gaps.row_gap;
            }
            active_pane
        } else {
            let flex_grow = self.pane_sizes.get(parent).map_or(1.0, |s| s.flex_grow);
            commands.entity(parent).remove::<PaneSplit>().insert(Node {
                flex_grow,
                flex_basis: Val::Px(0.0),
                align_items: AlignItems::Stretch,
                justify_content: JustifyContent::Stretch,
                ..Default::default()
            });
            commands.entity(sibling).try_despawn();
            parent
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

    pub(super) fn close_among_siblings(
        &self,
        pane: Entity,
        pane_siblings: &[Entity],
        closed: &HashSet<Entity>,
        closed_panes: &mut HashSet<Entity>,
        closer: &StackCloser,
        commands: &mut Commands,
    ) {
        closed_panes.insert(pane);
        commands.entity(pane).try_despawn();
        let newest = pane_siblings
            .iter()
            .copied()
            .max_by_key(|&entity| self.pane_ts.get(entity).map(|(_, ts)| ts.0).unwrap_or(0))
            .unwrap_or(pane_siblings[0]);
        let leaf = closer.panes.first_leaf(newest);
        let target = closer
            .first_stack_to_activate(leaf)
            .filter(|entity| !closed.contains(entity))
            .unwrap_or(leaf);
        commands.trigger(ActivateRequest { entity: target });
    }
}
