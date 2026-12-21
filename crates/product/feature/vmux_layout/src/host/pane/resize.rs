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

pub(super) const RESIZE_STEP: f32 = 0.05;

pub(super) struct PanePairResize {
    pub(super) pane_grow: f32,
    pub(super) sibling_grow: f32,
    pub(super) delta: f32,
    pub(super) parent_length: f32,
}

pub(super) struct PanePairSizes {
    pub(super) pane: f32,
    pub(super) sibling: f32,
}

impl From<PanePairResize> for PanePairSizes {
    fn from(resize: PanePairResize) -> Self {
        const MIN_PANE_PX: f32 = 60.0;
        let total = resize.pane_grow + resize.sibling_grow;
        let mut pane = resize.pane_grow + resize.delta;
        let mut sibling = resize.sibling_grow - resize.delta;
        let minimum = MIN_PANE_PX / resize.parent_length.max(1.0) * total;
        pane = pane.max(minimum);
        sibling = sibling.max(minimum);
        let adjusted_total = pane + sibling;
        if adjusted_total > 0.0 {
            pane = pane / adjusted_total * total;
            sibling = sibling / adjusted_total * total;
        }
        Self { pane, sibling }
    }
}

#[derive(Component, Clone, Debug, PartialEq)]
pub struct ResizeGrip {
    bounds: ComputedNode,
    previous_cursor: Option<CursorIcon>,
}

pub struct ResizeGripOps<'a>(pub &'a ResizeGrip);

impl ResizeGripOps<'_> {
    pub fn minimum_width(scale: f32) -> f32 {
        12.0 * scale
    }

    pub fn bounds(self) -> ComputedNode {
        self.0.bounds
    }

    pub fn contains(self, point: Vec2) -> bool {
        vmux_flex::ComputedNodeOps(&self.0.bounds).contains(point)
    }
}

impl ResizeGrip {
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
                let padding =
                    ((ResizeGripOps::minimum_width(scale) - (max.x - min.x)) * 0.5).max(0.0);
                min.x -= padding;
                max.x += padding;
            }
            PaneSplitDirection::Column => {
                let padding =
                    ((ResizeGripOps::minimum_width(scale) - (max.y - min.y)) * 0.5).max(0.0);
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
                || !crate::presentation::LayerOps(*layer).visible()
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
                        let grip = ResizeGrip::between(direction.direction, *previous, *next);
                        masks.0.push(ResizeGripOps(&grip).bounds());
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
            split.direction.apply_gaps(&mut node, gap);
        }
    }
}
