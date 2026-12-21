use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_flex::{ComputedNode, LogicalComputedNode};

use crate::pane::{Pane, PaneSplitDirection};
use crate::tab::Tab;

#[derive(SystemParam)]
pub(super) struct SplitFit<'w, 's> {
    panes: Query<'w, 's, (), With<Pane>>,
    tabs: Query<'w, 's, (), With<Tab>>,
    children: Query<'w, 's, &'static Children>,
    parents: Query<'w, 's, &'static ChildOf>,
    nodes: Query<'w, 's, &'static ComputedNode>,
}

impl SplitFit<'_, '_> {
    pub(super) const MIN_AUTO_SPLIT_WIDTH: f32 = 960.0;

    pub(super) fn constrain(
        &self,
        anchor: Entity,
        target: Entity,
        split: Option<PaneSplitDirection>,
        horizontal_only: bool,
    ) -> (Entity, Option<PaneSplitDirection>) {
        let Some(direction) = split else {
            return (target, None);
        };
        if (!horizontal_only || direction == PaneSplitDirection::Row)
            && !self.allows_auto_split(anchor)
        {
            return (anchor, None);
        }
        (target, Some(direction))
    }

    pub(super) fn allows_auto_split(&self, anchor: Entity) -> bool {
        let width = self.container_width(anchor);
        width <= 0.0 || width >= Self::MIN_AUTO_SPLIT_WIDTH
    }

    fn container_width(&self, anchor: Entity) -> f32 {
        let tab = self.ancestor_tab(anchor);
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

    fn ancestor_tab(&self, anchor: Entity) -> Option<Entity> {
        let mut current = anchor;
        for _ in 0..128 {
            if self.tabs.contains(current) {
                return Some(current);
            }
            current = self.parents.get(current).ok()?.parent();
        }
        None
    }
}
