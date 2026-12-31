use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;

#[cfg(feature = "geometry")]
use super::OverlayOpen;
use super::{
    Overlay, OverlayAlign, OverlayBounds, OverlayEdge, OverlayInset, OverlayPlacement, OverlaySet,
    OverlaySize, OverlayViewport, ViewportAnchor,
};

pub(super) struct OverlayPositioningPlugin;

impl Plugin for OverlayPositioningPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "geometry")]
        app.configure_sets(
            PostUpdate,
            OverlaySet::Layout
                .after(vmux_flex::LayoutSystems::Layout)
                .before(vmux_flex::LayoutSystems::PostLayout),
        )
        .add_systems(
            PostUpdate,
            (sync_viewport, ApplyDeferred, compute_bounds, sync_flex_node)
                .chain()
                .in_set(OverlaySet::Layout),
        );
        #[cfg(not(feature = "geometry"))]
        app.add_systems(PostUpdate, compute_bounds.in_set(OverlaySet::Layout));
    }
}

#[cfg(feature = "geometry")]
fn sync_viewport(
    contexts: Populated<(Entity, &vmux_flex::LayoutContext), Changed<vmux_flex::LayoutContext>>,
    mut viewports: Query<&mut OverlayViewport>,
    mut commands: Commands,
) {
    for (entity, context) in &contexts {
        if !context.scale_factor.is_finite()
            || context.scale_factor <= 0.0
            || !context.physical_size.is_finite()
            || context.physical_size.x <= 0.0
            || context.physical_size.y <= 0.0
        {
            continue;
        }
        let width = context.physical_size.x / context.scale_factor;
        let height = context.physical_size.y / context.scale_factor;
        if let Ok(mut viewport) = viewports.get_mut(entity) {
            viewport.width = width;
            viewport.height = height;
        } else {
            commands
                .entity(entity)
                .insert(OverlayViewport { width, height });
        }
    }
}

fn compute_bounds(
    viewports: Query<&OverlayViewport>,
    parents: Query<&ChildOf>,
    #[cfg(feature = "geometry")] targets: Query<&vmux_flex::ComputedNode>,
    #[cfg(not(feature = "geometry"))] targets: Query<&OverlayBounds, Without<Overlay>>,
    mut overlays: Populated<
        (
            Entity,
            &OverlayPlacement,
            Option<&OverlaySize>,
            Option<&mut OverlayBounds>,
        ),
        With<Overlay>,
    >,
    mut commands: Commands,
) {
    let default_viewport = viewports.iter().next().copied().unwrap_or_default();
    for (entity, placement, size, existing) in &mut overlays {
        let mut viewport = default_viewport;
        let mut current = entity;
        while let Ok(parent) = parents.get(current) {
            let ancestor = parent.parent();
            if let Ok(found) = viewports.get(ancestor) {
                viewport = *found;
                break;
            }
            current = ancestor;
        }
        let desired = size.copied().unwrap_or_default();
        let width = desired.width.max(0.0).min(viewport.width.max(0.0));
        let height = desired.height.max(0.0).min(viewport.height.max(0.0));
        let size = OverlaySize { width, height };
        let origin = match *placement {
            OverlayPlacement::Viewport { anchor, inset } => {
                OverlayOrigin::from((size, viewport, anchor, inset))
            }
            OverlayPlacement::At { x, y, anchor } => OverlayOrigin::from((size, x, y, anchor)),
            OverlayPlacement::Anchored {
                target,
                edge,
                align,
                offset,
            } => {
                #[cfg(feature = "geometry")]
                let target_rect = targets.get(target).ok().map(|node| {
                    let logical = vmux_flex::LogicalComputedNode::from(node).0;
                    let min = vmux_flex::NodeRect::from(logical).min();
                    OverlayBounds {
                        x: min.x,
                        y: min.y,
                        width: logical.size.x,
                        height: logical.size.y,
                    }
                });
                #[cfg(not(feature = "geometry"))]
                let target_rect = targets.get(target).ok().copied();
                match target_rect {
                    Some(rect) => OverlayOrigin::from((size, rect, edge, align, offset)),
                    None => OverlayOrigin::from((
                        size,
                        viewport,
                        ViewportAnchor::Center,
                        OverlayInset::default(),
                    )),
                }
            }
        };
        let max_x = (viewport.width - width).max(0.0);
        let max_y = (viewport.height - height).max(0.0);
        let computed = OverlayBounds {
            x: origin.x.clamp(0.0, max_x),
            y: origin.y.clamp(0.0, max_y),
            width,
            height,
        };
        if let Some(mut existing) = existing {
            if *existing != computed {
                *existing = computed;
            }
        } else {
            commands.entity(entity).insert(computed);
        }
    }
}

#[derive(Clone, Copy)]
struct OverlayOrigin {
    x: f32,
    y: f32,
}

impl From<(OverlaySize, OverlayViewport, ViewportAnchor, OverlayInset)> for OverlayOrigin {
    fn from(
        (size, viewport, anchor, inset): (
            OverlaySize,
            OverlayViewport,
            ViewportAnchor,
            OverlayInset,
        ),
    ) -> Self {
        let x = match anchor {
            ViewportAnchor::Left | ViewportAnchor::TopLeft | ViewportAnchor::BottomLeft => inset.x,
            ViewportAnchor::Center | ViewportAnchor::Top | ViewportAnchor::Bottom => {
                (viewport.width - size.width) * 0.5
            }
            ViewportAnchor::Right | ViewportAnchor::TopRight | ViewportAnchor::BottomRight => {
                viewport.width - size.width - inset.x
            }
        };
        let y = match anchor {
            ViewportAnchor::Top | ViewportAnchor::TopLeft | ViewportAnchor::TopRight => inset.y,
            ViewportAnchor::Center | ViewportAnchor::Left | ViewportAnchor::Right => {
                (viewport.height - size.height) * 0.5
            }
            ViewportAnchor::Bottom | ViewportAnchor::BottomLeft | ViewportAnchor::BottomRight => {
                viewport.height - size.height - inset.y
            }
        };
        Self { x, y }
    }
}

impl From<(OverlaySize, f32, f32, ViewportAnchor)> for OverlayOrigin {
    fn from((size, x, y, anchor): (OverlaySize, f32, f32, ViewportAnchor)) -> Self {
        let ox = match anchor {
            ViewportAnchor::Left | ViewportAnchor::TopLeft | ViewportAnchor::BottomLeft => 0.0,
            ViewportAnchor::Center | ViewportAnchor::Top | ViewportAnchor::Bottom => {
                size.width * 0.5
            }
            ViewportAnchor::Right | ViewportAnchor::TopRight | ViewportAnchor::BottomRight => {
                size.width
            }
        };
        let oy = match anchor {
            ViewportAnchor::Top | ViewportAnchor::TopLeft | ViewportAnchor::TopRight => 0.0,
            ViewportAnchor::Center | ViewportAnchor::Left | ViewportAnchor::Right => {
                size.height * 0.5
            }
            ViewportAnchor::Bottom | ViewportAnchor::BottomLeft | ViewportAnchor::BottomRight => {
                size.height
            }
        };
        Self {
            x: x - ox,
            y: y - oy,
        }
    }
}

impl
    From<(
        OverlaySize,
        OverlayBounds,
        OverlayEdge,
        OverlayAlign,
        OverlayInset,
    )> for OverlayOrigin
{
    fn from(
        (size, target, edge, align, offset): (
            OverlaySize,
            OverlayBounds,
            OverlayEdge,
            OverlayAlign,
            OverlayInset,
        ),
    ) -> Self {
        let align_h = match align {
            OverlayAlign::Start => target.x,
            OverlayAlign::Center => target.x + (target.width - size.width) * 0.5,
            OverlayAlign::End => target.x + target.width - size.width,
        };
        let align_v = match align {
            OverlayAlign::Start => target.y,
            OverlayAlign::Center => target.y + (target.height - size.height) * 0.5,
            OverlayAlign::End => target.y + target.height - size.height,
        };
        let (x, y) = match edge {
            OverlayEdge::Top => (align_h, target.y - size.height),
            OverlayEdge::Bottom => (align_h, target.y + target.height),
            OverlayEdge::Left => (target.x - size.width, align_v),
            OverlayEdge::Right => (target.x + target.width, align_v),
        };
        Self {
            x: x + offset.x,
            y: y + offset.y,
        }
    }
}

#[cfg(feature = "geometry")]
fn sync_flex_node(
    mut overlays: Populated<
        (&OverlayOpen, &OverlayBounds, &mut vmux_flex::Node),
        (
            With<Overlay>,
            Or<(Changed<OverlayOpen>, Changed<OverlayBounds>)>,
        ),
    >,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    let mut changed = false;
    for (open, bounds, mut node) in &mut overlays {
        let display = if open.0 {
            vmux_flex::Display::Flex
        } else {
            vmux_flex::Display::None
        };
        let left = vmux_flex::Val::Px(bounds.x);
        let top = vmux_flex::Val::Px(bounds.y);
        let width = vmux_flex::Val::Px(bounds.width);
        let height = vmux_flex::Val::Px(bounds.height);
        if node.position_type != vmux_flex::PositionType::Absolute
            || node.display != display
            || node.left != left
            || node.top != top
            || node.width != width
            || node.height != height
        {
            node.position_type = vmux_flex::PositionType::Absolute;
            node.display = display;
            node.left = left;
            node.top = top;
            node.width = width;
            node.height = height;
            changed = true;
        }
    }
    if changed && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}
