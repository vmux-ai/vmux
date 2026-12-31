use super::*;
use crate::{stack::Stack, tab::Tab};
use bevy_ecs::message::Messages;
use bevy_input::prelude::*;
use bevy_window::SystemCursorIcon;
use vmux_api::open_target::PaneDirection;
use vmux_cef::prelude::HostWindow;
use vmux_ecs::input::{
    PointerButtons, PointerCapture, PointerInput, PointerState, PointerTransition, PointerUpdated,
};
use vmux_ecs::{LastActivatedAt, PointerSet};

struct TestPointerPlugin;

impl Plugin for TestPointerPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerInput>()
            .add_message::<PointerUpdated>()
            .configure_sets(
                PreUpdate,
                (PointerSet::Receive, PointerSet::Apply, PointerSet::Route).chain(),
            )
            .add_systems(
                PreUpdate,
                (init_test_pointer, ApplyDeferred, clear_test_capture)
                    .chain()
                    .in_set(PointerSet::Receive),
            )
            .add_systems(PreUpdate, apply_test_pointer.in_set(PointerSet::Apply));
    }
}

fn init_test_pointer(
    windows: Query<Entity, (With<Window>, Without<PointerState>)>,
    mut commands: Commands,
) {
    for entity in &windows {
        commands
            .entity(entity)
            .insert((PointerState::default(), PointerCapture::default()));
    }
}

fn clear_test_capture(mut windows: Query<&mut PointerCapture, With<PointerState>>) {
    for mut capture in &mut windows {
        capture.consumed.clear();
        capture.suppressed.clear();
        capture.routed.clear();
    }
}

fn apply_test_pointer(
    mut inputs: MessageReader<PointerInput>,
    mut windows: Query<(&mut PointerState, &mut PointerCapture), With<Window>>,
    entities: Query<()>,
    mut updated: MessageWriter<PointerUpdated>,
) {
    for input in inputs.read() {
        let Ok((mut pointer, mut capture)) = windows.get_mut(input.window) else {
            continue;
        };
        let capture_owner = capture.claim.owner;
        if input.cancelled {
            capture.claim = Default::default();
        }
        let transition = PointerTransition::from((*pointer, *input));
        *pointer = transition.state;
        let mut event = transition.updated;
        event.capture_owner = capture_owner;
        updated.write(event);
    }
    for (_, mut capture) in &mut windows {
        if capture
            .claim
            .owner
            .is_some_and(|owner| !entities.contains(owner))
        {
            capture.claim = Default::default();
        }
    }
}

fn spawn_pane(app: &mut App, parent: Entity, flex_grow: f32, activated_at: i64) -> Entity {
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            Node {
                flex_grow,
                ..Default::default()
            },
            PaneSize { flex_grow },
            LastActivatedAt(activated_at),
            ChildOf(parent),
        ))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        LastActivatedAt(activated_at),
        ChildOf(pane),
    ));
    pane
}

fn split_geometry(direction: PaneSplitDirection) -> (Vec2, Vec2, Vec2, Vec2) {
    match direction {
        PaneSplitDirection::Row => (
            Vec2::new(1000.0, 500.0),
            Vec2::new(496.0, 500.0),
            Vec2::new(248.0, 250.0),
            Vec2::new(752.0, 250.0),
        ),
        PaneSplitDirection::Column => (
            Vec2::new(500.0, 1000.0),
            Vec2::new(500.0, 496.0),
            Vec2::new(250.0, 248.0),
            Vec2::new(250.0, 752.0),
        ),
    }
}

struct ResizeFixture {
    app: App,
    left: Entity,
    right: Entity,
    split: Entity,
    window: Option<Entity>,
}

impl ResizeFixture {
    fn new(left_grow: f32, right_grow: f32) -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            bevy_input::InputPlugin,
            TestPointerPlugin,
            ResizePlugin,
        ))
        .add_message::<bevy_window::CursorMoved>()
        .add_message::<bevy_window::WindowFocused>()
        .init_resource::<ButtonInput<MouseButton>>();
        app.world_mut().spawn(LayoutSettings::default());
        let tab = app
            .world_mut()
            .spawn((
                Tab::default(),
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ))
            .id();
        let split = app
            .world_mut()
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Row,
                },
                ComputedNode {
                    size: Vec2::new(1000.0, 500.0),
                    ..Default::default()
                },
                ChildOf(tab),
            ))
            .id();
        let left = spawn_pane(&mut app, split, left_grow, 10);
        let right = spawn_pane(&mut app, split, right_grow, 1);
        Self {
            app,
            left,
            right,
            split,
            window: None,
        }
    }

    fn native(direction: PaneSplitDirection) -> Self {
        let mut fixture = Self::new(1.0, 1.0);
        let window = fixture
            .app
            .world_mut()
            .spawn((Window::default(), vmux_ecs::Active))
            .id();
        fixture.window = Some(window);
        let (parent, size, previous, next) = split_geometry(direction);
        let world = fixture.app.world_mut();
        world.entity_mut(fixture.split).insert((
            HostWindow(window),
            crate::window::WindowHost(window),
            Node::default(),
            PaneSplit { direction },
            ComputedNode {
                size: parent,
                center: parent / 2.0,
                ..Default::default()
            },
        ));
        world.entity_mut(fixture.left).insert(ComputedNode {
            size,
            center: previous,
            ..Default::default()
        });
        world.entity_mut(fixture.right).insert(ComputedNode {
            size,
            center: next,
            ..Default::default()
        });
        fixture.app.update();
        fixture
    }

    fn pointer(&mut self, left: bool, position: Option<Vec2>) {
        let window = self.window.unwrap();
        let buttons = PointerButtons {
            left,
            ..Default::default()
        };
        let input = match position {
            Some(position) => PointerInput::from((window, position, buttons, true)),
            None => PointerInput::from((window, buttons)),
        };
        self.app.world_mut().write_message(input);
        self.app.update();
    }

    fn send(&mut self, request: ResizeRequest) {
        self.app
            .world_mut()
            .resource_mut::<Messages<ResizeRequest>>()
            .write(request);
        self.app.update();
    }

    fn grows(&self, pane: Entity) -> (f32, f32) {
        (
            self.app.world().get::<Node>(pane).unwrap().flex_grow,
            self.app.world().get::<PaneSize>(pane).unwrap().flex_grow,
        )
    }
}

#[test]
fn changed_pane_order_or_axis_cancels_capture_without_changing_sizes() {
    for change in 0..5 {
        let mut fixture = ResizeFixture::native(PaneSplitDirection::Row);
        let start = Vec2::new(500.0, 250.0);
        fixture.pointer(false, Some(start));
        fixture.pointer(true, Some(start));
        let previous = fixture.grows(fixture.left);
        let next = fixture.grows(fixture.right);
        match change {
            0 => {
                let middle = fixture.app.world_mut().spawn(Pane).id();
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.split)
                    .insert_children(1, &[middle]);
            }
            1 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.split)
                    .insert_children(0, &[fixture.right]);
            }
            2 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.split)
                    .insert(PaneSplit {
                        direction: PaneSplitDirection::Column,
                    });
            }
            3 => {
                let auxiliary = fixture.app.world_mut().spawn_empty().id();
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.split)
                    .insert_children(1, &[auxiliary]);
            }
            4 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.split)
                    .remove::<PaneSplit>();
            }
            _ => unreachable!(),
        }
        fixture.pointer(true, Some(start));
        assert_eq!(
            fixture.app.world().get::<PaneDrag>(fixture.split).is_some(),
            change == 3
        );
        assert_eq!(fixture.grows(fixture.left), previous);
        assert_eq!(fixture.grows(fixture.right), next);
        if change != 3 {
            assert!(
                fixture
                    .app
                    .world()
                    .get::<ResizeGrip>(fixture.window.unwrap())
                    .is_none()
            );
        }
    }
}

#[test]
fn overlay_input_blocks_capture_and_cancels_an_existing_drag() {
    for scope in 0..3 {
        let mut fixture = ResizeFixture::native(PaneSplitDirection::Row);
        let start = Vec2::new(500.0, 250.0);
        fixture.pointer(false, Some(start));
        let overlay = fixture
            .app
            .world_mut()
            .spawn((vmux_contract::WindowOverlay, vmux_ecs::KeyboardOwner))
            .id();
        if scope != 1 {
            let window = if scope == 2 {
                fixture.app.world_mut().spawn(Window::default()).id()
            } else {
                fixture.window.unwrap()
            };
            fixture
                .app
                .world_mut()
                .entity_mut(overlay)
                .insert((HostWindow(window), crate::window::WindowHost(window)));
        }
        fixture.pointer(true, Some(start));
        if scope == 2 {
            assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_some());
            fixture.app.world_mut().entity_mut(overlay).insert((
                HostWindow(fixture.window.unwrap()),
                crate::window::WindowHost(fixture.window.unwrap()),
            ));
            fixture.pointer(true, Some(Vec2::new(600.0, 250.0)));
        } else {
            assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_none());
            fixture.app.world_mut().entity_mut(overlay).despawn();
            fixture.pointer(true, Some(Vec2::new(600.0, 250.0)));
        }
        assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_none());
        assert!(
            fixture
                .app
                .world()
                .get::<ResizeGrip>(fixture.window.unwrap())
                .is_none()
        );
        assert_eq!(fixture.grows(fixture.left), (1.0, 1.0));
        assert_eq!(fixture.grows(fixture.right), (1.0, 1.0));
    }
}

#[test]
fn empty_endpoint_cancels_drag_without_resizing_or_retaining_capture() {
    for empty_previous in [true, false] {
        let mut fixture = ResizeFixture::native(PaneSplitDirection::Row);
        let start = Vec2::new(500.0, 250.0);
        fixture.pointer(false, Some(start));
        fixture.pointer(true, Some(start));
        assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_some());
        let endpoint = if empty_previous {
            fixture.left
        } else {
            fixture.right
        };
        fixture
            .app
            .world_mut()
            .entity_mut(endpoint)
            .insert(ComputedNode::default());
        fixture.pointer(true, Some(Vec2::new(600.0, 250.0)));
        assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_none());
        assert!(
            fixture
                .app
                .world()
                .get::<PointerCapture>(fixture.window.unwrap())
                .unwrap()
                .claim
                .owner
                .is_none()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<ResizeGrip>(fixture.window.unwrap())
                .is_none()
        );
        assert_eq!(fixture.grows(fixture.left), (1.0, 1.0));
        assert_eq!(fixture.grows(fixture.right), (1.0, 1.0));
    }
}

#[test]
fn native_pointer_resizes_each_axis_and_releases_without_a_winit_mouse_event() {
    for direction in [PaneSplitDirection::Row, PaneSplitDirection::Column] {
        let mut fixture = ResizeFixture::native(direction);
        let (start, moved) = match direction {
            PaneSplitDirection::Row => (Vec2::new(500.0, 250.0), Vec2::new(600.0, 250.0)),
            PaneSplitDirection::Column => (Vec2::new(250.0, 500.0), Vec2::new(250.0, 600.0)),
        };
        fixture.pointer(false, Some(start));
        fixture.pointer(true, Some(start));
        assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_some());
        assert!(
            !fixture
                .app
                .world()
                .resource::<ButtonInput<MouseButton>>()
                .pressed(MouseButton::Left)
        );
        fixture.pointer(true, Some(moved));
        let previous = fixture.grows(fixture.left);
        let next = fixture.grows(fixture.right);
        assert!((previous.0 - 1.2).abs() < 0.0001);
        assert!((next.0 - 0.8).abs() < 0.0001);
        assert_eq!(previous.0, previous.1);
        assert_eq!(next.0, next.1);
        fixture.pointer(false, None);
        assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_none());
        assert_eq!(fixture.grows(fixture.left), previous);
        let window = fixture.window.unwrap();
        let sequence = fixture
            .app
            .world()
            .get::<PointerState>(window)
            .unwrap()
            .sequence;
        let capture = fixture.app.world().get::<PointerCapture>(window).unwrap();
        assert_eq!(capture.claim.owner, None);
        assert!(capture.suppressed.contains(&sequence));
        fixture.pointer(false, Some(moved));
        let sequence = fixture
            .app
            .world()
            .get::<PointerState>(window)
            .unwrap()
            .sequence;
        assert!(
            !fixture
                .app
                .world()
                .get::<PointerCapture>(window)
                .unwrap()
                .suppressed
                .contains(&sequence)
        );
    }
}

#[test]
fn pointer_cannot_start_a_resize_in_another_window() {
    let mut fixture = ResizeFixture::native(PaneSplitDirection::Row);
    let window = fixture.app.world_mut().spawn(Window::default()).id();
    let split = fixture
        .app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            Node::default(),
            ComputedNode {
                size: Vec2::new(800.0, 500.0),
                center: Vec2::new(400.0, 250.0),
                ..Default::default()
            },
            HostWindow(window),
            crate::window::WindowHost(window),
        ))
        .id();
    let previous = spawn_pane(&mut fixture.app, split, 1.0, 1);
    let next = spawn_pane(&mut fixture.app, split, 1.0, 1);
    fixture
        .app
        .world_mut()
        .entity_mut(previous)
        .insert(ComputedNode {
            size: Vec2::new(396.0, 500.0),
            center: Vec2::new(198.0, 250.0),
            ..Default::default()
        });
    fixture
        .app
        .world_mut()
        .entity_mut(next)
        .insert(ComputedNode {
            size: Vec2::new(396.0, 500.0),
            center: Vec2::new(602.0, 250.0),
            ..Default::default()
        });
    fixture.pointer(false, Some(Vec2::new(400.0, 250.0)));
    fixture.pointer(true, Some(Vec2::new(400.0, 250.0)));
    assert!(fixture.app.world().get::<PaneDrag>(split).is_none());
    assert_eq!(fixture.grows(previous), (1.0, 1.0));
    assert_eq!(fixture.grows(next), (1.0, 1.0));
}

#[test]
fn divider_capture_uses_the_press_before_motion_in_the_same_frame() {
    for direction in [PaneSplitDirection::Row, PaneSplitDirection::Column] {
        for (start, end, captured) in [(500.0, 700.0, true), (470.0, 500.0, false)] {
            let mut fixture = ResizeFixture::native(direction);
            let start = match direction {
                PaneSplitDirection::Row => Vec2::new(start, 250.0),
                PaneSplitDirection::Column => Vec2::new(250.0, start),
            };
            let end = match direction {
                PaneSplitDirection::Row => Vec2::new(end, 250.0),
                PaneSplitDirection::Column => Vec2::new(250.0, end),
            };
            fixture.pointer(false, Some(start));
            fixture.app.world_mut().write_message(PointerInput::from((
                fixture.window.unwrap(),
                start,
                PointerButtons {
                    left: true,
                    ..Default::default()
                },
                false,
            )));
            fixture.pointer(true, Some(end));
            assert_eq!(
                fixture.app.world().get::<PaneDrag>(fixture.split).is_some(),
                captured
            );
            if captured {
                fixture.app.update();
                assert!((fixture.grows(fixture.left).0 - 1.4).abs() < 0.0001);
                assert!((fixture.grows(fixture.right).0 - 0.6).abs() < 0.0001);
            }
        }
    }
}

#[test]
fn expanded_grip_previews_capture_and_restores_the_cursor_at_each_scale() {
    for direction in [PaneSplitDirection::Row, PaneSplitDirection::Column] {
        for (scale, coordinate, outside) in [(1.0, 505.0, 520.0), (2.0, 510.0, 530.0)] {
            let mut fixture = ResizeFixture::native(direction);
            let window = fixture.window.unwrap();
            fixture
                .app
                .world_mut()
                .entity_mut(window)
                .insert(CursorIcon::from(SystemCursorIcon::Pointer));
            for entity in [fixture.left, fixture.right] {
                fixture
                    .app
                    .world_mut()
                    .get_mut::<ComputedNode>(entity)
                    .unwrap()
                    .inverse_scale_factor = 1.0 / scale;
            }
            let (position, moved, missed, icon) = match direction {
                PaneSplitDirection::Row => (
                    Vec2::new(coordinate, 250.0),
                    Vec2::new(coordinate + 100.0, 250.0),
                    Vec2::new(outside, 250.0),
                    SystemCursorIcon::ColResize,
                ),
                PaneSplitDirection::Column => (
                    Vec2::new(250.0, coordinate),
                    Vec2::new(250.0, coordinate + 100.0),
                    Vec2::new(250.0, outside),
                    SystemCursorIcon::RowResize,
                ),
            };
            fixture.pointer(false, Some(position));
            assert_eq!(
                fixture.app.world().get::<CursorIcon>(window),
                Some(&CursorIcon::from(icon))
            );
            assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_none());
            fixture.pointer(true, Some(position));
            assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_some());
            assert_eq!(
                fixture.app.world().get::<CursorIcon>(window),
                Some(&CursorIcon::from(SystemCursorIcon::Grabbing))
            );
            fixture.pointer(true, Some(moved));
            assert!(fixture.grows(fixture.left).0 > 1.0);
            assert!(fixture.grows(fixture.right).0 < 1.0);
            fixture.pointer(false, None);
            assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_none());
            assert!(fixture.app.world().get::<ResizeGrip>(window).is_none());
            assert_eq!(
                fixture.app.world().get::<CursorIcon>(window),
                Some(&CursorIcon::from(SystemCursorIcon::Pointer))
            );
            fixture.pointer(false, Some(missed));
            fixture.pointer(true, Some(missed));
            assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_none());
            fixture.pointer(true, Some(position));
            assert!(fixture.app.world().get::<PaneDrag>(fixture.split).is_none());
            assert!(fixture.app.world().get::<ResizeGrip>(window).is_none());
        }
    }
}

#[test]
fn split_gap_only_applies_on_split_axis() {
    let row = crate::pane::PaneSplitGaps::from((PaneSplitDirection::Row, 8.0));
    let column = crate::pane::PaneSplitGaps::from((PaneSplitDirection::Column, 8.0));

    assert_eq!(row.column_gap, Val::Px(8.0));
    assert_eq!(row.row_gap, Val::Px(0.0));
    assert_eq!(column.column_gap, Val::Px(0.0));
    assert_eq!(column.row_gap, Val::Px(8.0));
}

#[test]
fn applying_split_gap_clears_cross_axis_gap() {
    let split = PaneSplit {
        direction: PaneSplitDirection::Row,
    };
    let mut node = Node {
        column_gap: Val::Px(16.0),
        row_gap: Val::Px(16.0),
        ..Default::default()
    };

    let _ = crate::pane::PaneSplitGapsApplied::from((split.direction, &mut node, 8.0));

    assert_eq!(node.column_gap, Val::Px(8.0));
    assert_eq!(node.row_gap, Val::Px(0.0));
}

#[test]
fn resize_command_updates_node_and_persisted_size() {
    let mut fixture = ResizeFixture::new(1.0, 1.0);

    fixture.send(ResizeRequest {
        direction: Some(PaneDirection::Right),
    });

    let left = fixture.grows(fixture.left);
    let right = fixture.grows(fixture.right);
    assert!(left.0 > 1.0);
    assert!(right.0 < 1.0);
    assert_eq!(left.0, left.1);
    assert_eq!(right.0, right.1);
}

#[test]
fn equalize_command_updates_node_and_persisted_size() {
    let mut fixture = ResizeFixture::new(2.0, 1.0);

    fixture.send(ResizeRequest { direction: None });

    assert_eq!(fixture.grows(fixture.left), (1.0, 1.0));
    assert_eq!(fixture.grows(fixture.right), (1.0, 1.0));
}
