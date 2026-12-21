use bevy::ecs::system::SystemParam;
use bevy::{ecs::relationship::Relationship, prelude::*};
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
struct ResizeTarget<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    splits: Query<'w, 's, &'static PaneSplit>,
    all_children: Query<'w, 's, &'static Children>,
}

impl ResizeTarget<'_, '_> {
    fn split_children(&self, active: Entity) -> Option<Vec<Entity>> {
        let parent = self.parents.get(active).map(Relationship::get).ok()?;
        if !self.splits.contains(parent) {
            return None;
        }
        let children = self.all_children.get(parent).ok()?;
        Some(children.iter().collect())
    }

    fn adjacent_pair(
        &self,
        active: Entity,
        direction: PaneDirection,
    ) -> Option<(Entity, Entity, Entity, PaneSplitDirection)> {
        let axis = match direction {
            PaneDirection::Left | PaneDirection::Right => PaneSplitDirection::Row,
            PaneDirection::Top | PaneDirection::Bottom => PaneSplitDirection::Column,
        };
        let after = matches!(direction, PaneDirection::Right | PaneDirection::Bottom);
        let mut child = active;
        let mut parent = None;
        for _ in 0..10 {
            let Ok(candidate) = self.parents.get(child).map(Relationship::get) else {
                break;
            };
            if self
                .splits
                .get(candidate)
                .is_ok_and(|split| split.direction == axis)
            {
                parent = Some(candidate);
                break;
            }
            child = candidate;
        }
        let parent = parent?;
        let siblings: Vec<Entity> = self.all_children.get(parent).ok()?.iter().collect();
        let index = siblings.iter().position(|entity| *entity == child)?;
        let sibling = if after {
            *siblings.get(index + 1)?
        } else {
            siblings[index.checked_sub(1)?]
        };
        Some((parent, child, sibling, axis))
    }
}

#[derive(SystemParam)]
pub(super) struct PaneSizer<'w, 's> {
    sizes: ParamSet<
        'w,
        's,
        (
            Query<'w, 's, &'static mut Node>,
            Query<'w, 's, &'static mut PaneSize>,
            Query<'w, 's, &'static ComputedNode>,
        ),
    >,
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
        {
            let mut nodes = self.sizes.p0();
            for child in children {
                if let Ok(mut node) = nodes.get_mut(*child) {
                    node.flex_grow = 1.0;
                }
            }
        }
        let mut pane_sizes = self.sizes.p1();
        for child in children {
            if let Ok(mut size) = pane_sizes.get_mut(*child) {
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
        let parent_length = {
            let layouts = self.sizes.p2();
            let size = layouts
                .get(parent)
                .map(|layout| layout.size)
                .unwrap_or(Vec2::ZERO);
            match axis {
                PaneSplitDirection::Row => size.x,
                PaneSplitDirection::Column => size.y,
            }
        };
        let (pane_grow, sibling_grow) = {
            let nodes = self.sizes.p0();
            (
                nodes.get(child).map_or(1.0, |node| node.flex_grow),
                nodes.get(sibling).map_or(1.0, |node| node.flex_grow),
            )
        };
        let total_grow = pane_grow + sibling_grow;
        let (pane_grow, sibling_grow) = Self::clamped_pair(
            pane_grow,
            sibling_grow,
            RESIZE_STEP * total_grow,
            parent_length,
        );
        {
            let mut nodes = self.sizes.p0();
            if let Ok(mut node) = nodes.get_mut(child) {
                node.flex_grow = pane_grow;
            }
            if let Ok(mut node) = nodes.get_mut(sibling) {
                node.flex_grow = sibling_grow;
            }
        }
        let mut pane_sizes = self.sizes.p1();
        if let Ok(mut size) = pane_sizes.get_mut(child) {
            size.flex_grow = pane_grow;
        }
        if let Ok(mut size) = pane_sizes.get_mut(sibling) {
            size.flex_grow = sibling_grow;
        }
    }
}

fn apply(
    mut reader: MessageReader<ResizeRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    target: ResizeTarget,
    mut sizer: PaneSizer,
) {
    for request in reader.read() {
        let (_, Some(active), _) = focus.resolve(active_tab.get()) else {
            continue;
        };

        match request.direction {
            None => {
                if let Some(children) = target.split_children(active) {
                    sizer.equalize(&children);
                }
            }
            Some(direction) => {
                if let Some((parent, child, sibling, axis)) =
                    target.adjacent_pair(active, direction)
                {
                    sizer.resize_pair(parent, child, sibling, axis);
                }
            }
        }
    }
}
