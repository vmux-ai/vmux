use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_math::prelude::*;
use vmux_flex::prelude::*;

use super::super::PaneSplitDirection;
use super::{PaneSize, RESIZE_STEP};

#[derive(SystemParam)]
pub(super) struct PaneSizer<'w, 's> {
    nodes: Query<'w, 's, &'static mut Node>,
    pane_sizes: Query<'w, 's, &'static mut PaneSize>,
    layouts: Query<'w, 's, &'static ComputedNode>,
}

impl PaneSizer<'_, '_> {
    pub(super) fn clamped_pair(
        pane_grow: f32,
        sibling_grow: f32,
        delta: f32,
        parent_length: f32,
    ) -> (f32, f32) {
        const MIN_PANE_PX: f32 = 60.0;
        let total = pane_grow + sibling_grow;
        let minimum = MIN_PANE_PX / parent_length.max(1.0) * total;
        let mut pane = (pane_grow + delta).max(minimum);
        let mut sibling = (sibling_grow - delta).max(minimum);
        let adjusted_total = pane + sibling;
        if adjusted_total > 0.0 {
            pane = pane / adjusted_total * total;
            sibling = sibling / adjusted_total * total;
        }
        (pane, sibling)
    }

    pub(super) fn equalize(&mut self, children: &[Entity]) {
        for child in children {
            if let Ok(mut node) = self.nodes.get_mut(*child) {
                node.flex_grow = 1.0;
            }
            if let Ok(mut size) = self.pane_sizes.get_mut(*child) {
                size.flex_grow = 1.0;
            }
        }
    }

    pub(super) fn resize_pair(
        &mut self,
        parent: Entity,
        child: Entity,
        sibling: Entity,
        axis: PaneSplitDirection,
    ) {
        let size = self
            .layouts
            .get(parent)
            .map(|layout| layout.size)
            .unwrap_or(Vec2::ZERO);
        let parent_length = match axis {
            PaneSplitDirection::Row => size.x,
            PaneSplitDirection::Column => size.y,
        };
        let pane_grow = self.nodes.get(child).map_or(1.0, |node| node.flex_grow);
        let sibling_grow = self.nodes.get(sibling).map_or(1.0, |node| node.flex_grow);
        let total_grow = pane_grow + sibling_grow;
        let (pane_grow, sibling_grow) = Self::clamped_pair(
            pane_grow,
            sibling_grow,
            RESIZE_STEP * total_grow,
            parent_length,
        );
        if let Ok(mut node) = self.nodes.get_mut(child) {
            node.flex_grow = pane_grow;
        }
        if let Ok(mut node) = self.nodes.get_mut(sibling) {
            node.flex_grow = sibling_grow;
        }
        if let Ok(mut size) = self.pane_sizes.get_mut(child) {
            size.flex_grow = pane_grow;
        }
        if let Ok(mut size) = self.pane_sizes.get_mut(sibling) {
            size.flex_grow = sibling_grow;
        }
    }
}
