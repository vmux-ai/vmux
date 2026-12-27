use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_math::prelude::*;
use vmux_flex::{ComputedNode, LogicalComputedNode};

use crate::pane::{Pane, PaneSize, PaneSplit, PaneSplitDirection};

use super::query::PlacementTopology;

#[derive(SystemParam)]
pub(super) struct SplitFit<'w, 's> {
    panes: Query<'w, 's, (), With<Pane>>,
    splits: Query<'w, 's, &'static PaneSplit>,
    children: Query<'w, 's, &'static Children>,
    parents: Query<'w, 's, &'static ChildOf>,
    nodes: Query<'w, 's, &'static ComputedNode>,
    weights: Query<'w, 's, &'static PaneSize>,
}

impl SplitFit<'_, '_> {
    pub(super) const MIN_AUTO_SPLIT_WIDTH: f32 = 960.0;

    pub(super) fn constrain(
        &self,
        anchor: Entity,
        target: Entity,
        split: Option<PaneSplitDirection>,
        horizontal_only: bool,
        topology: &PlacementTopology,
    ) -> (Entity, Option<PaneSplitDirection>) {
        let Some(direction) = split else {
            return (target, None);
        };
        if !horizontal_only || direction == PaneSplitDirection::Row {
            let width = self.container_width(anchor, topology);
            if width > 0.0 && width < Self::MIN_AUTO_SPLIT_WIDTH {
                return (anchor, None);
            }
        }
        (target, Some(direction))
    }

    fn container_width(&self, anchor: Entity, topology: &PlacementTopology) -> f32 {
        let tab = topology.tab(anchor);
        if let Some(tab) = tab
            && let Ok(node) = self.nodes.get(tab)
        {
            let width = LogicalComputedNode::from(node).0.size.x;
            if width > 0.0 {
                return width;
            }
        }
        let mut root = anchor;
        while let Ok(parent) = self.parents.get(root) {
            let next = parent.parent();
            if !self.panes.contains(next) {
                break;
            }
            root = next;
        }
        let Ok(node) = self.nodes.get(root) else {
            return 0.0;
        };
        let root_width = LogicalComputedNode::from(node).0.size.x;
        if root_width <= 0.0 {
            return 0.0;
        }
        let mut siblings = 0.0;
        if let Some(tab) = tab
            && let Ok(children) = self.children.get(tab)
        {
            for child in children {
                if self.panes.contains(*child)
                    && let Ok(child_node) = self.nodes.get(*child)
                {
                    siblings += LogicalComputedNode::from(child_node).0.size.x;
                }
            }
        }
        siblings.max(root_width)
    }

    pub(super) fn axis(&self, pane: Entity) -> PaneSplitDirection {
        let mut current = pane;
        let mut scale = Vec2::ONE;
        let mut size = Vec2::ZERO;
        for _ in 0..128 {
            if let Ok(node) = self.nodes.get(current)
                && node.size != Vec2::ZERO
            {
                size = node.size * scale;
                break;
            }
            let Ok(parent) = self.parents.get(current) else {
                break;
            };
            let parent = parent.parent();
            if let Ok(split) = self.splits.get(parent) {
                let mut total = 0.0;
                if let Ok(children) = self.children.get(parent) {
                    for child in children {
                        if self.panes.contains(*child) {
                            total += self.weights.get(*child).map_or(1.0, |s| s.flex_grow);
                        }
                    }
                }
                let weight = self.weights.get(current).map_or(1.0, |s| s.flex_grow);
                let factor = if total > 0.0 { weight / total } else { 1.0 };
                match split.direction {
                    PaneSplitDirection::Row => scale.x *= factor,
                    PaneSplitDirection::Column => scale.y *= factor,
                }
            }
            current = parent;
        }
        if size.x >= size.y {
            PaneSplitDirection::Row
        } else {
            PaneSplitDirection::Column
        }
    }
}
