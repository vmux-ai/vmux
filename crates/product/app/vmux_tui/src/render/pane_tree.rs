use bevy_ecs::prelude::{Entity, RelationshipTarget};
use vmux_layout::pane::PaneSplitDirection;

use crate::world::{Divider, LayoutProjection, Rect, SplitAxis};

impl LayoutProjection<'_, '_> {
    pub(super) fn root_pane_of(&self, tab: Entity) -> Option<Entity> {
        self.children
            .get(tab)
            .ok()?
            .iter()
            .find(|&child| self.panes.contains(child))
    }

    pub(crate) fn focused_pane_in(&self, tab: Entity) -> Option<Entity> {
        let root = self.root_pane_of(tab)?;
        let mut leaves = Vec::new();
        self.collect_leaves(root, &mut leaves);
        leaves.into_iter().max_by_key(|&leaf| {
            self.panes
                .get(leaf)
                .ok()
                .and_then(|(_, _, ts)| ts.map(|t| t.0))
                .unwrap_or(0)
        })
    }

    fn collect_leaves(&self, pane: Entity, out: &mut Vec<Entity>) {
        if self.panes.get(pane).ok().and_then(|(s, _, _)| s).is_none() {
            out.push(pane);
            return;
        }
        if let Ok(children) = self.children.get(pane) {
            for child in children.iter() {
                if self.panes.contains(child) {
                    self.collect_leaves(child, out);
                }
            }
        }
    }

    pub(crate) fn terminal_of(&self, stack: Entity) -> Option<Entity> {
        self.children
            .get(stack)
            .ok()?
            .iter()
            .find(|&child| self.terminals.contains(child))
    }

    pub(super) fn layout_pane_subtree(
        &self,
        pane: Entity,
        area: Rect,
        pane_gap: bool,
        rects: &mut Vec<(Entity, Rect)>,
        dividers: &mut Vec<Divider>,
    ) {
        let Some(split) = self.panes.get(pane).ok().and_then(|(split, _, _)| split) else {
            rects.push((pane, area));
            return;
        };
        let children: Vec<Entity> = self
            .children
            .get(pane)
            .map(|list| list.iter().filter(|&c| self.panes.contains(c)).collect())
            .unwrap_or_default();
        if children.is_empty() {
            rects.push((pane, area));
            return;
        }
        let axis = match split.direction {
            PaneSplitDirection::Row => SplitAxis::Vertical,
            PaneSplitDirection::Column => SplitAxis::Horizontal,
        };
        self.layout_split_children(pane, &children, axis, area, pane_gap, rects, dividers);
    }
}
