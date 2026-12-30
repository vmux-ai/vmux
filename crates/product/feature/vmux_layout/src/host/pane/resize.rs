pub use crate::{PaneSize, PaneSplitGaps};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_math::prelude::*;
use bevy_window::{CursorIcon, Window};
use command::PaneSizer;
use pointer::PointerResizePlugin;
use vmux_api::open_target::PaneDirection;
use vmux_cef::prelude::HostWindow;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_flex::prelude::*;
use vmux_store::Save;

use super::{Pane, PaneSplit, PaneSplitDirection, ResizeRequest};
use crate::host::command::LayoutRequestSet;
use crate::settings::LayoutSettings;
use crate::stack::{ActiveTabParam, LayoutFocus};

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
            .add_plugins((
                WorkspaceStoredPlugin::<PaneSize>::default(),
                PointerResizePlugin,
            ))
            .add_systems(Update, apply.in_set(LayoutRequestSet::Handle))
            .add_systems(Last, publish_masks.in_set(vmux_ecs::PointerSet::Publish))
            .add_systems(PostUpdate, sync_split_gaps);
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct PaneDrag {
    previous: Entity,
    next: Entity,
    direction: PaneSplitDirection,
    start_position: f32,
    previous_grow: f32,
    next_grow: f32,
}

pub(super) const RESIZE_STEP: f32 = 0.05;

pub const RESIZE_GRIP_MINIMUM_WIDTH: f32 = 12.0;

#[derive(Component, Clone, Debug, PartialEq)]
pub struct ResizeGrip {
    pub(super) bounds: ComputedNode,
    previous_cursor: Option<CursorIcon>,
}

impl From<(PaneSplitDirection, ComputedNode, ComputedNode)> for ResizeGrip {
    fn from((direction, previous, next): (PaneSplitDirection, ComputedNode, ComputedNode)) -> Self {
        let prev = NodeRect::from(previous);
        let next_rect = NodeRect::from(next);
        let scale = prev.scale().max(next_rect.scale());
        let (mut min, mut max) = match direction {
            PaneSplitDirection::Row => (
                Vec2::new(prev.max().x, prev.min().y.min(next_rect.min().y)),
                Vec2::new(next_rect.min().x, prev.max().y.max(next_rect.max().y)),
            ),
            PaneSplitDirection::Column => (
                Vec2::new(prev.min().x.min(next_rect.min().x), prev.max().y),
                Vec2::new(prev.max().x.max(next_rect.max().x), next_rect.min().y),
            ),
        };
        match direction {
            PaneSplitDirection::Row => {
                let padding =
                    ((RESIZE_GRIP_MINIMUM_WIDTH * scale - (max.x - min.x)) * 0.5).max(0.0);
                min.x -= padding;
                max.x += padding;
            }
            PaneSplitDirection::Column => {
                let padding =
                    ((RESIZE_GRIP_MINIMUM_WIDTH * scale - (max.y - min.y)) * 0.5).max(0.0);
                min.y -= padding;
                max.y += padding;
            }
        }
        Self {
            bounds: ComputedNode {
                size: max - min,
                center: (min + max) * 0.5,
                inverse_scale_factor: previous.inverse_scale_factor,
                ..Default::default()
            },
            previous_cursor: None,
        }
    }
}

fn publish_masks(
    mut windows: Populated<(Entity, &Window, &mut ResizeGripMasks)>,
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
    overlays: Query<
        (
            Option<&HostWindow>,
            Option<&Node>,
            Option<&Visibility>,
            Has<vmux_ecs::KeyboardOwner>,
            Has<vmux_contract::OverlayShownInline>,
        ),
        With<vmux_contract::WindowOverlay>,
    >,
    splits: Query<(Entity, &PaneSplit, &Children), With<Pane>>,
    layouts: Query<&ComputedNode>,
) {
    for (window, native, mut masks) in &mut windows {
        masks.0.clear();
        let overlay_owns = overlays
            .iter()
            .any(|(owner, node, visibility, keyboard, inline)| {
                !owner.is_some_and(|owner| owner.0 != window)
                    && vmux_contract::OverlayState::resolve(
                        node.map_or(Display::Flex, |node| node.display),
                        visibility.copied().unwrap_or_default(),
                        keyboard,
                        inline,
                    )
                    .owns_input()
            });
        if !native.visible || !native.focused || overlay_owns {
            continue;
        }
        for (tab, parent, layer, node, visibility) in &tabs {
            if !spaces.contains(parent.parent())
                || *layer == crate::presentation::Layer::Hidden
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
                    if !NodeRect::from(previous).is_empty() && !NodeRect::from(next).is_empty() {
                        let grip = ResizeGrip::from((direction.direction, *previous, *next));
                        masks.0.push(grip.bounds);
                    }
                }
            }
        }
    }
}

fn sync_split_gaps(
    If(settings): If<Single<Ref<LayoutSettings>>>,
    mut splits: Populated<(Ref<PaneSplit>, &mut Node), With<Pane>>,
) {
    let settings_changed = settings.is_changed();
    let gap = settings.pane.gap;
    for (split, mut node) in &mut splits {
        if settings_changed || split.is_changed() || node.is_added() {
            let _ = crate::pane::PaneSplitGapsApplied::from((split.direction, &mut *node, gap));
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
