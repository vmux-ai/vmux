use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use bevy_reflect::Reflect;
use vmux_ecs::types::AppExt;

use positioning::OverlayPositioningPlugin;
use state::OverlayStatePlugin;

mod positioning;
mod state;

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
            .add_message::<OpenOverlay>()
            .add_message::<CloseOverlay>()
            .add_message::<DismissTopOverlay>()
            .add_message::<DismissOutsideOverlay>()
            .add_message::<MoveOverlay>()
            .add_message::<ResizeOverlay>()
            .add_message::<OverlayClosed>()
            .configure_sets(Update, (OverlaySet::Apply, OverlaySet::AfterApply).chain())
            .configure_sets(PostUpdate, OverlaySet::Layout)
            .add_plugins((OverlayStatePlugin, OverlayPositioningPlugin));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverlaySet {
    Apply,
    AfterApply,
    Layout,
}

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

pub struct OverlayBoundsOps<'a>(pub &'a OverlayBounds);

impl OverlayBoundsOps<'_> {
    pub fn contains(&self, point: Vec2) -> bool {
        point.x >= self.0.x
            && point.x <= self.0.x + self.0.width
            && point.y >= self.0.y
            && point.y <= self.0.y + self.0.height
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
