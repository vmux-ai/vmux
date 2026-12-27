use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemParam;
use bevy_math::prelude::*;
use vmux_api::open_target::PaneDirection;
use vmux_flex::prelude::*;

use super::super::{PaneSplit, PaneSplitDirection, ResizeRequest};
use super::{PaneSize, RESIZE_STEP};
use crate::{
    host::command::LayoutRequestSet,
    stack::{ActiveTabParam, LayoutFocus},
};

pub(super) struct CommandResizePlugin;

impl Plugin for CommandResizePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, apply.in_set(LayoutRequestSet::Handle));
    }
}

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

    fn equalize(&mut self, children: &[Entity]) {
        for child in children {
            if let Ok(mut node) = self.nodes.get_mut(*child) {
                node.flex_grow = 1.0;
            }
            if let Ok(mut size) = self.pane_sizes.get_mut(*child) {
                size.flex_grow = 1.0;
            }
        }
    }

    fn resize_pair(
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

fn apply(
    mut reader: PopulatedMessageReader<ResizeRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    parents: Query<&ChildOf>,
    splits: Query<&PaneSplit>,
    all_children: Query<&Children>,
    mut sizer: PaneSizer,
) {
    for request in reader.read() {
        let (_, Some(active), _) = focus.resolve(active_tab.get()) else {
            continue;
        };

        match request.direction {
            None => {
                if let Ok(parent) = parents.get(active).map(Relationship::get)
                    && splits.contains(parent)
                    && let Ok(children) = all_children.get(parent)
                {
                    let list: Vec<Entity> = children.iter().collect();
                    sizer.equalize(&list);
                }
            }
            Some(direction) => {
                let axis = match direction {
                    PaneDirection::Left | PaneDirection::Right => PaneSplitDirection::Row,
                    PaneDirection::Top | PaneDirection::Bottom => PaneSplitDirection::Column,
                };
                let after = matches!(direction, PaneDirection::Right | PaneDirection::Bottom);
                let mut child = active;
                let mut parent = None;
                for _ in 0..10 {
                    let Ok(candidate) = parents.get(child).map(Relationship::get) else {
                        break;
                    };
                    if splits
                        .get(candidate)
                        .is_ok_and(|split| split.direction == axis)
                    {
                        parent = Some(candidate);
                        break;
                    }
                    child = candidate;
                }
                let Some(parent) = parent else {
                    continue;
                };
                let Ok(siblings) = all_children.get(parent) else {
                    continue;
                };
                let siblings: Vec<Entity> = siblings.iter().collect();
                let Some(index) = siblings.iter().position(|entity| *entity == child) else {
                    continue;
                };
                let sibling = if after {
                    siblings.get(index + 1).copied()
                } else {
                    index
                        .checked_sub(1)
                        .and_then(|idx| siblings.get(idx).copied())
                };
                if let Some(sibling) = sibling {
                    sizer.resize_pair(parent, child, sibling, axis);
                }
            }
        }
    }
}
