use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use bevy_reflect::Reflect;
use vmux_ecs::types::AppExt;

#[vmux_ecs::types(
    Overlay,
    OverlayId,
    OverlayOpen,
    OverlayLayer,
    OverlaySize,
    OverlayInset,
    ViewportAnchor,
    OverlayEdge,
    OverlayAlign,
    OverlayPlacement,
    OverlayBehavior,
    OverlayBounds,
    OverlayPreviousFocus,
    OverlayViewport
)]
pub struct OverlayPlugin;

impl Plugin for OverlayPlugin {
    fn build(&self, app: &mut App) {
        app.register_types::<Self>()
            .init_resource::<OverlayLayerCounter>()
            .add_message::<OpenOverlay>()
            .add_message::<CloseOverlay>()
            .add_message::<DismissTopOverlay>()
            .add_message::<DismissOutsideOverlay>()
            .add_message::<MoveOverlay>()
            .add_message::<ResizeOverlay>()
            .add_message::<OverlayClosed>()
            .configure_sets(Update, (OverlaySet::Apply, OverlaySet::AfterApply).chain())
            .configure_sets(PostUpdate, OverlaySet::Layout)
            .add_systems(
                Update,
                (
                    open,
                    close,
                    dismiss_top,
                    dismiss_outside,
                    move_surface,
                    resize_surface,
                )
                    .chain()
                    .in_set(OverlaySet::Apply),
            );
        #[cfg(feature = "geometry")]
        app.configure_sets(
            PostUpdate,
            OverlaySet::Layout
                .after(vmux_flex::LayoutSystems::Layout)
                .before(vmux_flex::LayoutSystems::PostLayout),
        )
        .add_systems(
            PostUpdate,
            (sync_viewport, compute_bounds, sync_flex_node)
                .chain()
                .in_set(OverlaySet::Layout),
        );
        #[cfg(not(feature = "geometry"))]
        app.add_systems(PostUpdate, compute_bounds.in_set(OverlaySet::Layout));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverlaySet {
    Apply,
    AfterApply,
    Layout,
}

#[derive(Resource, Default)]
struct OverlayLayerCounter(u32);

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
pub struct Overlay;

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[reflect(Component)]
pub struct OverlayId(pub String);

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
pub struct OverlayOpen(pub bool);

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[reflect(Component)]
pub struct OverlayLayer(pub u32);

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Component)]
pub struct OverlaySize {
    pub width: f32,
    pub height: f32,
}

impl Default for OverlaySize {
    fn default() -> Self {
        Self {
            width: 480.0,
            height: 320.0,
        }
    }
}

#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
pub struct OverlayInset {
    pub x: f32,
    pub y: f32,
}

impl Default for OverlayInset {
    fn default() -> Self {
        Self { x: 16.0, y: 16.0 }
    }
}

#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewportAnchor {
    #[default]
    Center,
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayEdge {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayAlign {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Component)]
pub enum OverlayPlacement {
    Viewport {
        anchor: ViewportAnchor,
        inset: OverlayInset,
    },
    At {
        x: f32,
        y: f32,
        anchor: ViewportAnchor,
    },
    Anchored {
        target: Entity,
        edge: OverlayEdge,
        align: OverlayAlign,
        offset: OverlayInset,
    },
}

impl Default for OverlayPlacement {
    fn default() -> Self {
        Self::Viewport {
            anchor: ViewportAnchor::Center,
            inset: OverlayInset::default(),
        }
    }
}

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq, Eq)]
#[reflect(Component)]
pub struct OverlayBehavior {
    pub blocking: bool,
    pub dismiss_on_outside: bool,
    pub dismiss_on_escape: bool,
    pub restore_focus: bool,
}

impl Default for OverlayBehavior {
    fn default() -> Self {
        Self {
            blocking: true,
            dismiss_on_outside: true,
            dismiss_on_escape: true,
            restore_focus: true,
        }
    }
}

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Component)]
pub struct OverlayBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl OverlayBounds {
    pub fn contains(self, point: Vec2) -> bool {
        point.x >= self.x
            && point.x <= self.x + self.width
            && point.y >= self.y
            && point.y <= self.y + self.height
    }
}

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq, Eq)]
#[reflect(Component)]
pub struct OverlayPreviousFocus(pub Entity);

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Component)]
pub struct OverlayViewport {
    pub width: f32,
    pub height: f32,
}

impl Default for OverlayViewport {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 720.0,
        }
    }
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenOverlay {
    pub overlay: Entity,
    pub previous_focus: Option<Entity>,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseOverlay {
    pub overlay: Entity,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DismissTopOverlay;

#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct DismissOutsideOverlay {
    pub point: Vec2,
}

#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct MoveOverlay {
    pub overlay: Entity,
    pub placement: OverlayPlacement,
}

#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct ResizeOverlay {
    pub overlay: Entity,
    pub width: f32,
    pub height: f32,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlayClosed {
    pub overlay: Entity,
    pub restore_focus: Option<Entity>,
}

fn open(
    mut requests: MessageReader<OpenOverlay>,
    mut counter: ResMut<OverlayLayerCounter>,
    mut overlays: Query<(&mut OverlayOpen, Option<&mut OverlayLayer>), With<Overlay>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((mut open, layer)) = overlays.get_mut(request.overlay) else {
            continue;
        };
        counter.0 = counter.0.saturating_add(1);
        let next_layer = counter.0;
        open.0 = true;
        if let Some(mut layer) = layer {
            layer.0 = next_layer;
        } else {
            commands
                .entity(request.overlay)
                .insert(OverlayLayer(next_layer));
        }
        if let Some(previous) = request.previous_focus {
            commands
                .entity(request.overlay)
                .insert(OverlayPreviousFocus(previous));
        }
    }
}

fn close(
    mut requests: MessageReader<CloseOverlay>,
    mut overlays: Query<
        (
            &mut OverlayOpen,
            Option<&OverlayBehavior>,
            Option<&OverlayPreviousFocus>,
        ),
        With<Overlay>,
    >,
    mut closed: MessageWriter<OverlayClosed>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((mut open, behavior, previous)) = overlays.get_mut(request.overlay) else {
            continue;
        };
        if !open.0 {
            continue;
        }
        open.0 = false;
        let restore_focus = if behavior.copied().unwrap_or_default().restore_focus {
            previous.map(|item| item.0)
        } else {
            None
        };
        commands
            .entity(request.overlay)
            .remove::<OverlayPreviousFocus>();
        closed.write(OverlayClosed {
            overlay: request.overlay,
            restore_focus,
        });
    }
}

fn dismiss_top(
    mut requests: MessageReader<DismissTopOverlay>,
    mut overlays: Query<
        (
            Entity,
            &mut OverlayOpen,
            Option<&OverlayLayer>,
            Option<&OverlayBehavior>,
            Option<&OverlayPreviousFocus>,
        ),
        With<Overlay>,
    >,
    mut closed: MessageWriter<OverlayClosed>,
    mut commands: Commands,
) {
    for _ in requests.read() {
        let top = overlays
            .iter()
            .filter(|(_, open, _, _, _)| open.0)
            .max_by_key(|(_, _, layer, _, _)| layer.map_or(0, |value| value.0))
            .map(|(entity, _, _, behavior, previous)| {
                (
                    entity,
                    behavior.copied().unwrap_or_default(),
                    previous.map(|item| item.0),
                )
            });
        let Some((entity, behavior, previous)) = top else {
            continue;
        };
        if !behavior.dismiss_on_escape {
            continue;
        }
        if let Ok((_, mut open, _, _, _)) = overlays.get_mut(entity) {
            open.0 = false;
        }
        commands.entity(entity).remove::<OverlayPreviousFocus>();
        closed.write(OverlayClosed {
            overlay: entity,
            restore_focus: behavior.restore_focus.then_some(previous).flatten(),
        });
    }
}

fn dismiss_outside(
    mut requests: MessageReader<DismissOutsideOverlay>,
    mut overlays: Query<
        (
            Entity,
            &mut OverlayOpen,
            Option<&OverlayLayer>,
            Option<&OverlayBehavior>,
            Option<&OverlayBounds>,
            Option<&OverlayPreviousFocus>,
        ),
        With<Overlay>,
    >,
    mut closed: MessageWriter<OverlayClosed>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let top = overlays
            .iter()
            .filter(|(_, open, _, _, _, _)| open.0)
            .max_by_key(|(_, _, layer, _, _, _)| layer.map_or(0, |value| value.0))
            .map(|(entity, _, _, behavior, bounds, previous)| {
                (
                    entity,
                    behavior.copied().unwrap_or_default(),
                    bounds.copied(),
                    previous.map(|item| item.0),
                )
            });
        let Some((entity, behavior, bounds, previous)) = top else {
            continue;
        };
        if !behavior.dismiss_on_outside || bounds.is_some_and(|rect| rect.contains(request.point)) {
            continue;
        }
        if let Ok((_, mut open, _, _, _, _)) = overlays.get_mut(entity) {
            open.0 = false;
        }
        commands.entity(entity).remove::<OverlayPreviousFocus>();
        closed.write(OverlayClosed {
            overlay: entity,
            restore_focus: behavior.restore_focus.then_some(previous).flatten(),
        });
    }
}

fn move_surface(
    mut requests: MessageReader<MoveOverlay>,
    mut overlays: Query<&mut OverlayPlacement, With<Overlay>>,
) {
    for request in requests.read() {
        if let Ok(mut placement) = overlays.get_mut(request.overlay) {
            *placement = request.placement;
        }
    }
}

fn resize_surface(
    mut requests: MessageReader<ResizeOverlay>,
    mut overlays: Query<&mut OverlaySize, With<Overlay>>,
) {
    for request in requests.read() {
        if let Ok(mut size) = overlays.get_mut(request.overlay) {
            size.width = request.width.max(0.0);
            size.height = request.height.max(0.0);
        }
    }
}

#[cfg(feature = "geometry")]
fn sync_viewport(
    contexts: Query<(Entity, &vmux_flex::LayoutContext), Changed<vmux_flex::LayoutContext>>,
    mut viewports: Query<&mut OverlayViewport>,
    mut commands: Commands,
) {
    for (entity, context) in &contexts {
        if !context.is_valid() {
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

#[cfg(feature = "geometry")]
type TargetBoundsQuery<'w, 's> = Query<'w, 's, &'static vmux_flex::ComputedNode>;

#[cfg(not(feature = "geometry"))]
type TargetBoundsQuery<'w, 's> = Query<'w, 's, &'static OverlayBounds, Without<Overlay>>;

fn compute_bounds(
    viewports: Query<&OverlayViewport>,
    parents: Query<&ChildOf>,
    targets: TargetBoundsQuery,
    mut overlays: Query<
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
        let (raw_x, raw_y) = match *placement {
            OverlayPlacement::Viewport { anchor, inset } => {
                viewport_anchored_origin(viewport, width, height, anchor, inset)
            }
            OverlayPlacement::At { x, y, anchor } => {
                let (ox, oy) = anchor_offset(width, height, anchor);
                (x - ox, y - oy)
            }
            OverlayPlacement::Anchored {
                target,
                edge,
                align,
                offset,
            } => {
                #[cfg(feature = "geometry")]
                let target_rect = targets.get(target).ok().map(|node| {
                    let logical = node.to_logical();
                    let min = logical.min();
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
                    Some(rect) => anchored_origin(rect, width, height, edge, align, offset),
                    None => viewport_anchored_origin(
                        viewport,
                        width,
                        height,
                        ViewportAnchor::Center,
                        OverlayInset::default(),
                    ),
                }
            }
        };
        let max_x = (viewport.width - width).max(0.0);
        let max_y = (viewport.height - height).max(0.0);
        let computed = OverlayBounds {
            x: raw_x.clamp(0.0, max_x),
            y: raw_y.clamp(0.0, max_y),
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

fn viewport_anchored_origin(
    viewport: OverlayViewport,
    width: f32,
    height: f32,
    anchor: ViewportAnchor,
    inset: OverlayInset,
) -> (f32, f32) {
    let x = match anchor {
        ViewportAnchor::Left | ViewportAnchor::TopLeft | ViewportAnchor::BottomLeft => inset.x,
        ViewportAnchor::Center | ViewportAnchor::Top | ViewportAnchor::Bottom => {
            (viewport.width - width) * 0.5
        }
        ViewportAnchor::Right | ViewportAnchor::TopRight | ViewportAnchor::BottomRight => {
            viewport.width - width - inset.x
        }
    };
    let y = match anchor {
        ViewportAnchor::Top | ViewportAnchor::TopLeft | ViewportAnchor::TopRight => inset.y,
        ViewportAnchor::Center | ViewportAnchor::Left | ViewportAnchor::Right => {
            (viewport.height - height) * 0.5
        }
        ViewportAnchor::Bottom | ViewportAnchor::BottomLeft | ViewportAnchor::BottomRight => {
            viewport.height - height - inset.y
        }
    };
    (x, y)
}

fn anchor_offset(width: f32, height: f32, anchor: ViewportAnchor) -> (f32, f32) {
    let x = match anchor {
        ViewportAnchor::Left | ViewportAnchor::TopLeft | ViewportAnchor::BottomLeft => 0.0,
        ViewportAnchor::Center | ViewportAnchor::Top | ViewportAnchor::Bottom => width * 0.5,
        ViewportAnchor::Right | ViewportAnchor::TopRight | ViewportAnchor::BottomRight => width,
    };
    let y = match anchor {
        ViewportAnchor::Top | ViewportAnchor::TopLeft | ViewportAnchor::TopRight => 0.0,
        ViewportAnchor::Center | ViewportAnchor::Left | ViewportAnchor::Right => height * 0.5,
        ViewportAnchor::Bottom | ViewportAnchor::BottomLeft | ViewportAnchor::BottomRight => height,
    };
    (x, y)
}

fn anchored_origin(
    target: OverlayBounds,
    width: f32,
    height: f32,
    edge: OverlayEdge,
    align: OverlayAlign,
    offset: OverlayInset,
) -> (f32, f32) {
    let align_h = match align {
        OverlayAlign::Start => target.x,
        OverlayAlign::Center => target.x + (target.width - width) * 0.5,
        OverlayAlign::End => target.x + target.width - width,
    };
    let align_v = match align {
        OverlayAlign::Start => target.y,
        OverlayAlign::Center => target.y + (target.height - height) * 0.5,
        OverlayAlign::End => target.y + target.height - height,
    };
    let (x, y) = match edge {
        OverlayEdge::Top => (align_h, target.y - height),
        OverlayEdge::Bottom => (align_h, target.y + target.height),
        OverlayEdge::Left => (target.x - width, align_v),
        OverlayEdge::Right => (target.x + target.width, align_v),
    };
    (x + offset.x, y + offset.y)
}

#[cfg(feature = "geometry")]
fn sync_flex_node(
    mut overlays: Query<
        (&OverlayOpen, &OverlayBounds, &mut vmux_flex::Node),
        (
            With<Overlay>,
            Or<(Changed<OverlayOpen>, Changed<OverlayBounds>)>,
        ),
    >,
) {
    for (open, bounds, mut node) in &mut overlays {
        node.position_type = vmux_flex::PositionType::Absolute;
        node.display = if open.0 {
            vmux_flex::Display::Flex
        } else {
            vmux_flex::Display::None
        };
        node.left = vmux_flex::Val::Px(bounds.x);
        node.top = vmux_flex::Val::Px(bounds.y);
        node.width = vmux_flex::Val::Px(bounds.width);
        node.height = vmux_flex::Val::Px(bounds.height);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins(OverlayPlugin);
        let root = app
            .world_mut()
            .spawn(OverlayViewport {
                width: 1000.0,
                height: 600.0,
            })
            .id();
        (app, root)
    }

    #[test]
    fn viewport_and_coordinate_placements_compute_exact_clamped_bounds() {
        let (mut app, root) = test_app();
        let centered = app
            .world_mut()
            .spawn((
                Overlay,
                OverlayOpen(true),
                OverlayPlacement::Viewport {
                    anchor: ViewportAnchor::Center,
                    inset: OverlayInset::default(),
                },
                OverlaySize {
                    width: 400.0,
                    height: 200.0,
                },
                ChildOf(root),
            ))
            .id();
        let top_right = app
            .world_mut()
            .spawn((
                Overlay,
                OverlayOpen(true),
                OverlayPlacement::Viewport {
                    anchor: ViewportAnchor::TopRight,
                    inset: OverlayInset { x: 24.0, y: 12.0 },
                },
                OverlaySize {
                    width: 240.0,
                    height: 100.0,
                },
                ChildOf(root),
            ))
            .id();
        let floating = app
            .world_mut()
            .spawn((
                Overlay,
                OverlayOpen(true),
                OverlayPlacement::At {
                    x: 950.0,
                    y: 560.0,
                    anchor: ViewportAnchor::TopLeft,
                },
                OverlaySize {
                    width: 200.0,
                    height: 120.0,
                },
                ChildOf(root),
            ))
            .id();

        app.update();

        assert_eq!(
            app.world().get::<OverlayBounds>(centered),
            Some(&OverlayBounds {
                x: 300.0,
                y: 200.0,
                width: 400.0,
                height: 200.0,
            })
        );
        assert_eq!(
            app.world().get::<OverlayBounds>(top_right),
            Some(&OverlayBounds {
                x: 736.0,
                y: 12.0,
                width: 240.0,
                height: 100.0,
            })
        );
        assert_eq!(
            app.world().get::<OverlayBounds>(floating),
            Some(&OverlayBounds {
                x: 800.0,
                y: 480.0,
                width: 200.0,
                height: 120.0,
            })
        );
    }

    #[test]
    fn z_order_dismissal_and_focus_restoration_follow_overlay_behavior() {
        let (mut app, root) = test_app();
        let button = app.world_mut().spawn(Name::new("Trigger")).id();
        let first = app
            .world_mut()
            .spawn((
                Overlay,
                OverlayOpen(false),
                OverlayPlacement::default(),
                OverlayBehavior::default(),
                ChildOf(root),
            ))
            .id();
        let second = app
            .world_mut()
            .spawn((
                Overlay,
                OverlayOpen(false),
                OverlayPlacement::At {
                    x: 100.0,
                    y: 100.0,
                    anchor: ViewportAnchor::TopLeft,
                },
                OverlaySize {
                    width: 200.0,
                    height: 100.0,
                },
                OverlayBehavior::default(),
                ChildOf(root),
            ))
            .id();

        app.world_mut().write_message(OpenOverlay {
            overlay: first,
            previous_focus: Some(button),
        });
        app.world_mut().write_message(OpenOverlay {
            overlay: second,
            previous_focus: Some(first),
        });
        app.update();

        assert!(
            app.world().get::<OverlayLayer>(second).unwrap().0
                > app.world().get::<OverlayLayer>(first).unwrap().0
        );

        app.world_mut().write_message(DismissOutsideOverlay {
            point: Vec2::new(150.0, 150.0),
        });
        app.update();
        assert!(app.world().get::<OverlayOpen>(second).unwrap().0);

        app.world_mut().write_message(DismissOutsideOverlay {
            point: Vec2::new(10.0, 10.0),
        });
        app.update();
        assert!(!app.world().get::<OverlayOpen>(second).unwrap().0);
        assert!(app.world().get::<OverlayOpen>(first).unwrap().0);

        let closed: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<OverlayClosed>>()
            .drain()
            .collect();
        assert_eq!(
            closed,
            vec![OverlayClosed {
                overlay: second,
                restore_focus: Some(first),
            }]
        );

        app.world_mut().write_message(DismissTopOverlay);
        app.update();
        assert!(!app.world().get::<OverlayOpen>(first).unwrap().0);
        let closed: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<OverlayClosed>>()
            .drain()
            .collect();
        assert_eq!(
            closed,
            vec![OverlayClosed {
                overlay: first,
                restore_focus: Some(button),
            }]
        );
    }

    #[test]
    fn anchored_placement_tracks_target_bounds_and_clamps_to_viewport() {
        let (mut app, root) = test_app();
        #[cfg(feature = "geometry")]
        let target = app
            .world_mut()
            .spawn((
                vmux_flex::ComputedNode {
                    size: Vec2::new(100.0, 32.0),
                    center: Vec2::new(930.0, 56.0),
                    ..Default::default()
                },
                ChildOf(root),
            ))
            .id();
        #[cfg(not(feature = "geometry"))]
        let target = app
            .world_mut()
            .spawn((
                OverlayBounds {
                    x: 880.0,
                    y: 40.0,
                    width: 100.0,
                    height: 32.0,
                },
                ChildOf(root),
            ))
            .id();
        let popover = app
            .world_mut()
            .spawn((
                Overlay,
                OverlayOpen(true),
                OverlayPlacement::Anchored {
                    target,
                    edge: OverlayEdge::Bottom,
                    align: OverlayAlign::Start,
                    offset: OverlayInset { x: 0.0, y: 6.0 },
                },
                OverlaySize {
                    width: 240.0,
                    height: 150.0,
                },
                ChildOf(root),
            ))
            .id();

        app.update();

        assert_eq!(
            app.world().get::<OverlayBounds>(popover),
            Some(&OverlayBounds {
                x: 760.0,
                y: 78.0,
                width: 240.0,
                height: 150.0,
            })
        );
    }
}
