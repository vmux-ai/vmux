use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use bevy_math::prelude::*;
use bevy_window::Window;
use vmux_cef::prelude::HostWindow;
use vmux_cef::prelude::WebviewSource;
use vmux_contract::layout::WindowDragRegionEvent;
use vmux_contract::layout::surface::LayoutCef;
use vmux_contract::layout::window::{VmuxWindow, WindowHierarchy};
use vmux_contract::overlay::{OverlayShownInline, OverlayState, WindowOverlay};
use vmux_ecs::UiEvent;
use vmux_ecs::page::HostsPage;
use vmux_flex::prelude::{ComputedNode, Display, LayoutSystems, Node, Visibility};
use vmux_page::webview::{
    ClippedDragRegion, DragRegionHit, PublishedWindowDragRegions, WindowDragRegion,
};

use crate::host::LayoutPointerCapture;

pub(crate) struct WindowDragPlugin;

impl Plugin for WindowDragPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, initialize_regions)
            .add_observer(region)
            .add_systems(PostUpdate, publish_region.after(LayoutSystems::Layout));
        if app
            .world_mut()
            .query_filtered::<Entity, With<PublishedWindowDragRegions>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Published window drag regions"),
                PublishedWindowDragRegions::default(),
            ));
        }
    }
}

#[derive(Component, Default)]
struct ReportedWindowDragRegions(std::collections::BTreeMap<String, WindowDragRegionEvent>);

fn initialize_regions(
    webviews: Populated<
        Entity,
        (
            Or<(Added<WebviewSource>, Added<HostsPage>)>,
            Without<ReportedWindowDragRegions>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &webviews {
        commands
            .entity(entity)
            .insert(ReportedWindowDragRegions::default());
    }
}

fn region(
    trigger: On<UiEvent<WindowDragRegionEvent>>,
    mut reported: Query<&mut ReportedWindowDragRegions>,
) {
    let Ok(mut reported) = reported.get_mut(trigger.event_target()) else {
        return;
    };
    let region = trigger.event().payload.clone();
    if region.removed {
        reported.0.remove(&region.id);
    } else {
        reported.0.insert(region.id.clone(), region);
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub struct WindowDragRegions<'w, 's> {
    reported: Query<'w, 's, (Entity, &'static ReportedWindowDragRegions)>,
    viewports: Query<'w, 's, (Entity, &'static ComputedNode), With<VmuxWindow>>,
    hierarchy: WindowHierarchy<'w, 's>,
    overlays: Query<
        'w,
        's,
        (
            Entity,
            Option<&'static Node>,
            Option<&'static Visibility>,
            Has<vmux_ecs::KeyboardOwner>,
            Has<OverlayShownInline>,
        ),
        With<WindowOverlay>,
    >,
    captures: Query<'w, 's, &'static HostWindow, (With<LayoutCef>, LayoutPointerCapture)>,
}

impl WindowDragRegions<'_, '_> {
    fn from_report(
        reported: &WindowDragRegionEvent,
        header: ComputedNode,
    ) -> Option<WindowDragRegion> {
        let rect = vmux_flex::NodeRect::from(header);
        if rect.is_empty()
            || !reported.left.is_finite()
            || !reported.top.is_finite()
            || !reported.width.is_finite()
            || !reported.height.is_finite()
        {
            return None;
        }
        Option::<WindowDragRegion>::from(ClippedDragRegion {
            left: reported.left,
            top: reported.top,
            width: reported.width,
            height: reported.height,
            bounds_min: rect.min(),
            bounds_max: rect.max(),
            scale: rect.scale(),
        })
    }

    fn blocked(&self, window: Entity) -> bool {
        if self.captures.iter().any(|host| host.0 == window) {
            return true;
        }
        for (entity, node, visibility, keyboard, inline) in &self.overlays {
            if self
                .hierarchy
                .get(entity)
                .is_some_and(|owner| owner != window)
            {
                continue;
            }
            if OverlayState::resolve(
                node.map_or(Display::Flex, |node| node.display),
                visibility.copied().unwrap_or_default(),
                keyboard,
                inline,
            )
            .owns_input()
            {
                return true;
            }
        }
        false
    }

    pub fn contains(&self, window: Entity, position: Vec2) -> bool {
        if self.blocked(window) {
            return false;
        }
        let mut allowed = false;
        for (viewport_entity, viewport) in &self.viewports {
            if self.hierarchy.get(viewport_entity) != Some(window) {
                continue;
            }
            for (page, reported) in &self.reported {
                if self.hierarchy.get(page) != Some(window) {
                    continue;
                }
                for report in reported.0.values() {
                    let Some(region) = WindowDragRegions::from_report(report, *viewport) else {
                        continue;
                    };
                    if !bool::from(DragRegionHit(region, position.x, position.y)) {
                        continue;
                    }
                    if report.blocked {
                        return false;
                    }
                    allowed = true;
                }
            }
        }
        allowed
    }
}

fn publish_region(
    regions: WindowDragRegions,
    windows: Query<Entity, With<Window>>,
    If(mut published): If<Single<&mut PublishedWindowDragRegions>>,
) {
    published.allowed.clear();
    published.blocked.clear();
    for window in &windows {
        if regions.blocked(window) {
            continue;
        }
        for (viewport_entity, viewport) in &regions.viewports {
            if regions.hierarchy.get(viewport_entity) != Some(window) {
                continue;
            }
            for (page, reported) in &regions.reported {
                if regions.hierarchy.get(page) != Some(window) {
                    continue;
                }
                for report in reported.0.values() {
                    let Some(region) = WindowDragRegions::from_report(report, *viewport) else {
                        continue;
                    };
                    if report.blocked {
                        published.blocked.push((window, region));
                    } else {
                        published.allowed.push((window, region));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::system::RunSystemOnce;
    use vmux_contract::layout::window::WindowHost;
    use vmux_page::webview::DragPointQuery;

    struct HeaderNode;

    impl HeaderNode {
        fn at(min: Vec2, size: Vec2, inverse_scale_factor: f32) -> ComputedNode {
            ComputedNode {
                size,
                center: min + size * 0.5,
                inverse_scale_factor,
                ..ComputedNode::default()
            }
        }
    }

    #[test]
    fn a_reported_region_becomes_physical_pixels_in_window_space() {
        let header = HeaderNode::at(Vec2::new(16.0, 16.0), Vec2::new(2000.0, 168.0), 0.5);
        let reported = WindowDragRegionEvent {
            id: "trailing".to_string(),
            removed: false,
            blocked: false,
            left: 300.0,
            top: 8.0,
            width: 400.0,
            height: 40.0,
        };

        let region = WindowDragRegions::from_report(&reported, header).expect("region");

        assert_eq!(region.left_px, 600.0);
        assert_eq!(region.top_px, 16.0);
        assert_eq!(region.right_px, 1400.0);
        assert_eq!(region.bottom_px, 96.0);
        assert!(bool::from(DragRegionHit(region, 700.0, 20.0)));
        assert!(!bool::from(DragRegionHit(region, 599.0, 20.0)));
        assert!(!bool::from(DragRegionHit(region, 700.0, 97.0)));
    }

    #[test]
    fn a_region_reaching_past_the_header_is_clipped_to_it() {
        let header = HeaderNode::at(Vec2::ZERO, Vec2::new(1000.0, 168.0), 0.5);

        let region = WindowDragRegions::from_report(
            &WindowDragRegionEvent {
                id: "trailing".to_string(),
                removed: false,
                blocked: false,
                left: 400.0,
                top: 0.0,
                width: 400.0,
                height: 40.0,
            },
            header,
        )
        .expect("region");

        assert_eq!(region.right_px, 1000.0);
        assert!(!bool::from(DragRegionHit(region, 1001.0, 20.0)));
    }

    #[test]
    fn a_region_the_header_has_squeezed_away_is_not_draggable() {
        let header = HeaderNode::at(Vec2::ZERO, Vec2::new(200.0, 84.0), 1.0);

        assert_eq!(
            WindowDragRegions::from_report(
                &WindowDragRegionEvent {
                    id: "trailing".to_string(),
                    removed: false,
                    blocked: false,
                    left: 400.0,
                    top: 0.0,
                    width: 100.0,
                    height: 40.0,
                },
                header
            ),
            None
        );
        assert_eq!(
            WindowDragRegions::from_report(
                &WindowDragRegionEvent {
                    id: "trailing".to_string(),
                    removed: false,
                    blocked: false,
                    left: 10.0,
                    top: 0.0,
                    width: 0.0,
                    height: 40.0,
                },
                header
            ),
            None
        );
    }

    #[test]
    fn removing_a_reported_region_preserves_the_same_region_in_another_window() {
        let mut app = App::new();
        app.add_plugins(WindowDragPlugin);
        let first = app
            .world_mut()
            .spawn(ReportedWindowDragRegions::default())
            .id();
        let second = app
            .world_mut()
            .spawn(ReportedWindowDragRegions::default())
            .id();
        app.world_mut().trigger(UiEvent {
            page: first,
            payload: WindowDragRegionEvent {
                id: "leading".to_string(),
                removed: false,
                blocked: false,
                left: 10.0,
                top: 0.0,
                width: 20.0,
                height: 40.0,
            },
        });
        app.world_mut().trigger(UiEvent {
            page: second,
            payload: WindowDragRegionEvent {
                id: "leading".to_string(),
                removed: false,
                blocked: false,
                left: 30.0,
                top: 0.0,
                width: 20.0,
                height: 40.0,
            },
        });
        app.world_mut().trigger(UiEvent {
            page: first,
            payload: WindowDragRegionEvent {
                id: "leading".to_string(),
                removed: true,
                ..Default::default()
            },
        });

        assert!(
            app.world()
                .get::<ReportedWindowDragRegions>(first)
                .unwrap()
                .0
                .is_empty()
        );
        let other = app
            .world()
            .get::<ReportedWindowDragRegions>(second)
            .unwrap();
        assert_eq!(other.0.len(), 1);
        assert!(other.0.contains_key("leading"));
    }

    #[test]
    fn blocked_regions_override_allowed_regions() {
        let window = Entity::PLACEHOLDER;
        let regions = PublishedWindowDragRegions {
            allowed: vec![(
                window,
                WindowDragRegion {
                    left_px: 0.0,
                    top_px: 0.0,
                    right_px: 500.0,
                    bottom_px: 40.0,
                },
            )],
            blocked: vec![(
                window,
                WindowDragRegion {
                    left_px: 100.0,
                    top_px: 0.0,
                    right_px: 300.0,
                    bottom_px: 40.0,
                },
            )],
        };

        assert!(bool::from(DragPointQuery(&regions, window, 50.0, 20.0)));
        assert!(!bool::from(DragPointQuery(&regions, window, 200.0, 20.0)));
        assert!(bool::from(DragPointQuery(&regions, window, 400.0, 20.0)));
    }

    #[test]
    fn overlay_blocking_follows_its_window_and_unbound_overlays_remain_global() {
        let mut app = App::new();
        app.add_plugins(WindowDragPlugin);
        let first = app.world_mut().spawn(Window::default()).id();
        let second = app.world_mut().spawn(Window::default()).id();
        for window in [first, second] {
            app.world_mut().spawn((
                VmuxWindow,
                HostWindow(window),
                WindowHost(window),
                HeaderNode::at(Vec2::ZERO, Vec2::new(500.0, 40.0), 1.0),
            ));
            let mut reports = ReportedWindowDragRegions::default();
            reports.0.insert(
                "titlebar".into(),
                WindowDragRegionEvent {
                    id: "titlebar".into(),
                    left: 0.0,
                    top: 0.0,
                    width: 500.0,
                    height: 40.0,
                    ..Default::default()
                },
            );
            app.world_mut()
                .spawn((HostWindow(window), WindowHost(window), reports));
        }
        let parent = app
            .world_mut()
            .spawn((HostWindow(first), WindowHost(first)))
            .id();
        let overlay = app
            .world_mut()
            .spawn((
                WindowOverlay,
                vmux_ecs::KeyboardOwner,
                Node::default(),
                Visibility::Visible,
                ChildOf(parent),
            ))
            .id();
        app.update();
        let allowed = app
            .world_mut()
            .run_system_once(move |regions: WindowDragRegions| {
                [
                    regions.contains(first, Vec2::new(50.0, 20.0)),
                    regions.contains(second, Vec2::new(50.0, 20.0)),
                ]
            })
            .unwrap();
        assert_eq!(allowed, [false, true]);
        let published = app
            .world_mut()
            .query::<&PublishedWindowDragRegions>()
            .single(app.world())
            .expect("single PublishedWindowDragRegions")
            .clone();
        assert!(!bool::from(DragPointQuery(&published, first, 50.0, 20.0)));
        assert!(bool::from(DragPointQuery(&published, second, 50.0, 20.0)));
        app.world_mut().entity_mut(overlay).remove::<ChildOf>();
        app.update();
        let allowed = app
            .world_mut()
            .run_system_once(move |regions: WindowDragRegions| {
                [
                    regions.contains(first, Vec2::new(50.0, 20.0)),
                    regions.contains(second, Vec2::new(50.0, 20.0)),
                ]
            })
            .unwrap();
        assert_eq!(allowed, [false, false]);
        let published = app
            .world_mut()
            .query::<&PublishedWindowDragRegions>()
            .single(app.world())
            .expect("single PublishedWindowDragRegions")
            .clone();
        assert!(!bool::from(DragPointQuery(&published, first, 50.0, 20.0)));
        assert!(!bool::from(DragPointQuery(&published, second, 50.0, 20.0)));
    }
}
