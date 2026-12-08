pub use crate::{PaneSize, PaneSplitGaps};
use bevy::{
    prelude::*,
    window::{CursorIcon, Window},
};
use command::CommandResizePlugin;
use moonshine_save::prelude::*;
use pointer::PointerResizePlugin;
use vmux_ecs::store::StoreAppExt;
use vmux_flex::prelude::*;

use super::{OverlayInput, Pane, PaneSplit, PaneSplitDirection, ResizeRequest};
use crate::settings::LayoutSettings;

mod command;
mod pointer;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct PointerResizeSet;

#[derive(Component, Default)]
pub struct ResizeGripMasks(pub Vec<ComputedNode>);

pub(super) struct ResizePlugin;

impl Plugin for ResizePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ResizeRequest>()
            .register_required_components::<PaneSize, Save>()
            .register_stored::<PaneSize>()
            .add_plugins((CommandResizePlugin, PointerResizePlugin))
            .add_systems(Last, publish_masks.in_set(vmux_input::PointerSet::Publish))
            .add_systems(PostUpdate, sync_split_gaps);
    }
}

#[derive(Component)]
pub struct PaneDrag {
    previous: Entity,
    next: Entity,
    direction: PaneSplitDirection,
    start_position: f32,
    previous_grow: f32,
    next_grow: f32,
}

impl PaneDrag {
    const MIN_PANE_PX: f32 = 60.0;
    const RESIZE_STEP: f32 = 0.05;

    fn resized_pair(
        pane_grow: f32,
        sibling_grow: f32,
        delta: f32,
        parent_length: f32,
    ) -> (f32, f32) {
        let total = pane_grow + sibling_grow;
        let mut pane_grow = pane_grow + delta;
        let mut sibling_grow = sibling_grow - delta;
        let minimum = Self::MIN_PANE_PX / parent_length.max(1.0) * total;
        pane_grow = pane_grow.max(minimum);
        sibling_grow = sibling_grow.max(minimum);
        let adjusted_total = pane_grow + sibling_grow;
        if adjusted_total > 0.0 {
            pane_grow = pane_grow / adjusted_total * total;
            sibling_grow = sibling_grow / adjusted_total * total;
        }
        (pane_grow, sibling_grow)
    }

    fn matches(&self, split: &PaneSplit, siblings: impl Iterator<Item = Entity>) -> bool {
        if self.direction != split.direction {
            return false;
        }
        let mut previous = None;
        for next in siblings {
            if previous == Some(self.previous) && next == self.next {
                return true;
            }
            previous = Some(next);
        }
        false
    }
}

#[derive(Component, Clone, Debug, PartialEq)]
pub struct ResizeGrip {
    bounds: ComputedNode,
    previous_cursor: Option<CursorIcon>,
}

impl ResizeGrip {
    pub fn minimum_width(scale: f32) -> f32 {
        12.0 * scale
    }

    pub fn bounds(&self) -> ComputedNode {
        self.bounds
    }

    pub fn contains(&self, point: Vec2) -> bool {
        vmux_flex::ComputedNodeOps(&self.bounds).contains(point)
    }

    fn between(direction: PaneSplitDirection, previous: ComputedNode, next: ComputedNode) -> Self {
        let prev = vmux_flex::ComputedNodeOps(&previous);
        let next = vmux_flex::ComputedNodeOps(&next);
        let scale = prev.scale().max(next.scale());
        let (mut min, mut max) = match direction {
            PaneSplitDirection::Row => (
                Vec2::new(prev.max().x, prev.min().y.min(next.min().y)),
                Vec2::new(next.min().x, prev.max().y.max(next.max().y)),
            ),
            PaneSplitDirection::Column => (
                Vec2::new(prev.min().x.min(next.min().x), prev.max().y),
                Vec2::new(prev.max().x.max(next.max().x), next.min().y),
            ),
        };
        match direction {
            PaneSplitDirection::Row => {
                let padding = ((Self::minimum_width(scale) - (max.x - min.x)) * 0.5).max(0.0);
                min.x -= padding;
                max.x += padding;
            }
            PaneSplitDirection::Column => {
                let padding = ((Self::minimum_width(scale) - (max.y - min.y)) * 0.5).max(0.0);
                min.y -= padding;
                max.y += padding;
            }
        }
        Self {
            bounds: ComputedNode {
                size: max - min,
                center: (min + max) * 0.5,
                inverse_scale_factor: previous.inverse_scale_factor,
                ..default()
            },
            previous_cursor: None,
        }
    }
}

fn publish_masks(
    mut windows: Query<(Entity, &Window, &mut ResizeGripMasks)>,
    tabs: Query<
        (
            Entity,
            &ChildOf,
            &crate::presentation::Layer,
            &Node,
            &Visibility,
        ),
        (
            With<crate::tab::Tab>,
            With<vmux_ecs::Active>,
            Without<crate::presentation::Retiring>,
        ),
    >,
    spaces: Query<(), (With<crate::space::Space>, With<vmux_ecs::Active>)>,
    hierarchy: crate::window::WindowHierarchy,
    panes: crate::Hierarchy,
    overlays: OverlayInput,
    splits: Query<(Entity, &PaneSplit, &Children), With<Pane>>,
    layouts: Query<&ComputedNode>,
) {
    for (window, native, mut masks) in &mut windows {
        masks.0.clear();
        if !native.visible || !native.focused || overlays.owns(window) {
            continue;
        }
        for (tab, parent, layer, node, visibility) in &tabs {
            if !spaces.contains(parent.parent())
                || !layer.visible()
                || node.display == Display::None
                || *visibility == Visibility::Hidden
                || hierarchy.get(tab) != Some(window)
            {
                continue;
            }
            for (split, direction, children) in &splits {
                if !panes.contains(tab, split) {
                    continue;
                }
                let mut siblings = Vec::new();
                for child in children.iter() {
                    if panes.is_leaf(child) || splits.contains(child) {
                        siblings.push(child);
                    }
                }
                for pair in siblings.windows(2) {
                    let (Ok(previous), Ok(next)) = (layouts.get(pair[0]), layouts.get(pair[1]))
                    else {
                        continue;
                    };
                    if !vmux_flex::ComputedNodeOps(previous).is_empty()
                        && !vmux_flex::ComputedNodeOps(next).is_empty()
                    {
                        masks.0.push(
                            ResizeGrip::between(direction.direction, *previous, *next).bounds(),
                        );
                    }
                }
            }
        }
    }
}

fn sync_split_gaps(
    settings: Res<LayoutSettings>,
    mut splits: Query<(Ref<PaneSplit>, &mut Node), With<Pane>>,
) {
    let settings_changed = settings.is_changed();
    let gap = settings.pane.gap;
    for (split, mut node) in &mut splits {
        if settings_changed || split.is_changed() || node.is_added() {
            split.apply_gaps(&mut node, gap);
        }
    }
}
