use std::thread;
use std::time::Duration;

use super::*;
use crate::{
    host::command::LayoutRequestPlugin,
    pane::{PaneSplit, PaneSplitDirection},
    stack::Stack,
    tab::Tab,
};
use bevy_ecs::message::Messages;
use bevy_window::PrimaryWindow;
use vmux_api::open_target::PaneDirection;
use vmux_cef::prelude::HostWindow;
use vmux_contract::layout::LayoutContractPlugin;
use vmux_ecs::PointerSet;
use vmux_ecs::input::{
    PointerButtons, PointerCapture, PointerInput, PointerState, PointerTransition, PointerUpdated,
};
use vmux_manifest::settings::SettingsSection;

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

fn pane_stack(app: &App, pane: Entity) -> Entity {
    app.world()
        .get::<Children>(pane)
        .unwrap()
        .iter()
        .find(|&entity| app.world().get::<Stack>(entity).is_some())
        .unwrap()
}

struct FocusFixture {
    app: App,
}

impl FocusFixture {
    fn selection() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            crate::LayoutPlugin { runtime: false },
            FocusPlugin,
        ))
        .insert_resource(ButtonInput::<KeyCode>::default())
        .insert_resource(ButtonInput::<MouseButton>::default());
        <crate::settings::LayoutSettings as SettingsSection>::ensure_in(app.world_mut());
        app.world_mut().spawn(PrimaryWindow);
        Self { app }
    }

    fn hover() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            bevy_input::InputPlugin,
            TestPointerPlugin,
            crate::LayoutPlugin { runtime: false },
            LayoutContractPlugin,
            LayoutRequestPlugin,
            FocusPlugin,
            crate::active::ActivePlugin,
            crate::stack::StackPlugin,
        ))
        .add_message::<crate::tab::CloseTabRequest>()
        .add_message::<bevy_window::CursorMoved>()
        .add_message::<bevy_window::WindowFocused>()
        .insert_resource(ButtonInput::<KeyCode>::default())
        .insert_resource(ButtonInput::<MouseButton>::default());
        <crate::settings::LayoutSettings as SettingsSection>::ensure_in(app.world_mut());
        Self { app }
    }

    fn pane(&mut self, parent: Entity, center: Vec2, size: Vec2) -> Entity {
        let pane = self
            .app
            .world_mut()
            .spawn((
                Pane,
                Node::default(),
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                ChildOf(parent),
                ComputedNode {
                    size,
                    center,
                    ..Default::default()
                },
            ))
            .id();
        self.app.world_mut().spawn((
            Stack::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(pane),
        ));
        pane
    }

    fn select(&mut self, direction: PaneDirection) {
        self.app
            .world_mut()
            .resource_mut::<Messages<FocusRequest>>()
            .write(FocusRequest::direction(direction));
        self.app.update();
    }
}

#[test]
fn select_right_picks_most_recently_active_among_overlapping_neighbors() {
    let mut fixture = FocusFixture::selection();
    let tab = fixture
        .app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let row = fixture
        .app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let left = fixture.pane(row, Vec2::new(399.5, 450.0), Vec2::new(791.0, 892.0));
    let column = fixture
        .app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Column,
            },
            ChildOf(row),
        ))
        .id();
    let top = fixture.pane(column, Vec2::new(1199.5, 225.0), Vec2::new(793.0, 442.0));
    let bottom = fixture.pane(column, Vec2::new(1199.5, 675.0), Vec2::new(793.0, 442.0));

    fixture
        .app
        .world_mut()
        .entity_mut(bottom)
        .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
    thread::sleep(Duration::from_millis(2));
    fixture
        .app
        .world_mut()
        .entity_mut(top)
        .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
    thread::sleep(Duration::from_millis(2));
    fixture
        .app
        .world_mut()
        .entity_mut(left)
        .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));

    let previous_top = fixture.app.world().get::<LastActivatedAt>(top).unwrap().0;
    let previous_bottom = fixture
        .app
        .world()
        .get::<LastActivatedAt>(bottom)
        .unwrap()
        .0;
    assert!(previous_top > previous_bottom);

    fixture.select(PaneDirection::Right);

    assert!(fixture.app.world().get::<LastActivatedAt>(top).unwrap().0 > previous_top);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LastActivatedAt>(bottom)
            .unwrap()
            .0,
        previous_bottom
    );
}

#[test]
fn select_left_picks_full_height_neighbor_from_sub_split_pane() {
    let mut fixture = FocusFixture::selection();
    let tab = fixture
        .app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let row = fixture
        .app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let left = fixture.pane(row, Vec2::new(399.5, 450.0), Vec2::new(791.0, 892.0));
    let column = fixture
        .app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Column,
            },
            ChildOf(row),
        ))
        .id();
    let top = fixture.pane(column, Vec2::new(1199.5, 225.0), Vec2::new(793.0, 442.0));
    let bottom = fixture.pane(column, Vec2::new(1199.5, 675.0), Vec2::new(793.0, 442.0));

    fixture
        .app
        .world_mut()
        .entity_mut(left)
        .insert(LastActivatedAt(1));
    fixture
        .app
        .world_mut()
        .entity_mut(top)
        .insert(LastActivatedAt(10));
    fixture
        .app
        .world_mut()
        .entity_mut(bottom)
        .insert(LastActivatedAt(0));
    let previous_left = fixture.app.world().get::<LastActivatedAt>(left).unwrap().0;

    fixture.select(PaneDirection::Left);

    assert!(fixture.app.world().get::<LastActivatedAt>(left).unwrap().0 > previous_left);
}

#[test]
fn select_left_picks_left_neighbor_in_horizontal_split() {
    let mut fixture = FocusFixture::selection();
    let tab = fixture
        .app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let row = fixture
        .app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let left = fixture.pane(row, Vec2::new(400.0, 450.0), Vec2::new(800.0, 900.0));
    let right = fixture.pane(row, Vec2::new(1200.0, 450.0), Vec2::new(800.0, 900.0));

    fixture
        .app
        .world_mut()
        .entity_mut(right)
        .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
    thread::sleep(Duration::from_millis(2));

    fixture.select(PaneDirection::Left);

    let left_activity = fixture.app.world().get::<LastActivatedAt>(left).unwrap().0;
    let right_activity = fixture.app.world().get::<LastActivatedAt>(right).unwrap().0;
    assert!(left_activity > right_activity);
}

#[test]
fn shift_prevents_hover_from_activating_another_pane() {
    let mut fixture = HoverFixture::new();
    fixture
        .app
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ShiftLeft);

    fixture.app.update();

    assert_eq!(
        fixture
            .app
            .world()
            .get::<LastActivatedAt>(fixture.left)
            .unwrap()
            .0,
        1
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LastActivatedAt>(fixture.left_stack)
            .unwrap()
            .0,
        1
    );
}

struct HoverFixture {
    app: App,
    window: Entity,
    tab: Entity,
    left: Entity,
    left_stack: Entity,
    left_branch: Entity,
    right: Entity,
    right_stack: Entity,
}

impl HoverFixture {
    fn new() -> Self {
        let mut fixture = FocusFixture::hover();
        let (window, tab, row, left_branch) = {
            let world = fixture.app.world_mut();
            let window = world
                .spawn((Window::default(), PrimaryWindow, vmux_ecs::Active))
                .id();
            let root = world
                .spawn((HostWindow(window), crate::window::WindowHost(window)))
                .id();
            let tab = world
                .spawn((Tab::default(), LastActivatedAt(1), ChildOf(root)))
                .id();
            let row = world
                .spawn((
                    Pane,
                    PaneSplit {
                        direction: PaneSplitDirection::Row,
                    },
                    ChildOf(tab),
                ))
                .id();
            let left_branch = world
                .spawn((
                    Pane,
                    PaneSplit {
                        direction: PaneSplitDirection::Column,
                    },
                    LastActivatedAt(1),
                    ChildOf(row),
                ))
                .id();
            (window, tab, row, left_branch)
        };
        let left = fixture.pane(
            left_branch,
            Vec2::new(400.0, 225.0),
            Vec2::new(800.0, 450.0),
        );
        let bottom = fixture.pane(
            left_branch,
            Vec2::new(400.0, 675.0),
            Vec2::new(800.0, 450.0),
        );
        let right = fixture.pane(row, Vec2::new(1200.0, 450.0), Vec2::new(800.0, 900.0));
        for (pane, timestamp) in [(left, 1), (bottom, 2), (right, 10)] {
            let stack = pane_stack(&fixture.app, pane);
            let world = fixture.app.world_mut();
            world.entity_mut(pane).insert(LastActivatedAt(timestamp));
            world.entity_mut(stack).insert(LastActivatedAt(timestamp));
        }
        let left_stack = pane_stack(&fixture.app, left);
        let right_stack = pane_stack(&fixture.app, right);
        let mut result = Self {
            app: fixture.app,
            window,
            tab,
            left,
            left_stack,
            left_branch,
            right,
            right_stack,
        };
        result.app.update();
        result.pointer(Vec2::new(400.0, 225.0), false);
        result
    }

    fn pointer(&mut self, position: Vec2, pressed: bool) {
        self.pointer_with_modifiers(position, pressed, None);
    }

    fn pointer_with_modifiers(
        &mut self,
        position: Vec2,
        pressed: bool,
        modifiers: Option<KeyModifiers>,
    ) {
        let mut input = PointerInput::from((
            self.window,
            position,
            PointerButtons {
                left: pressed,
                ..Default::default()
            },
            !pressed,
        ));
        input.modifiers = modifiers;
        self.app.world_mut().write_message(input);
    }

    fn focused(&mut self) -> crate::active_pane::ActiveStack {
        let world = self.app.world_mut();
        let mut query = world.query::<&crate::active_pane::ActiveStack>();
        *query.single(world).unwrap()
    }
}

#[test]
fn inline_command_bar_keeps_its_pane_until_closed() {
    let mut fixture = HoverFixture::new();
    let bar = fixture
        .app
        .world_mut()
        .spawn((
            vmux_contract::WindowOverlay,
            vmux_contract::OverlayShownInline,
            HostWindow(fixture.window),
            crate::window::WindowHost(fixture.window),
            Node {
                display: Display::Flex,
                ..Default::default()
            },
            Visibility::Hidden,
        ))
        .id();
    fixture.app.update();
    assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
    fixture.pointer(Vec2::new(401.0, 225.0), true);
    fixture.app.update();
    assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
    fixture
        .app
        .world_mut()
        .entity_mut(bar)
        .remove::<vmux_contract::OverlayShownInline>();
    fixture.app.update();
    assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
    fixture.pointer(Vec2::new(402.0, 225.0), false);
    fixture.app.update();
    assert_eq!(fixture.focused().stack, Some(fixture.left_stack));
}

#[test]
fn overlay_input_preserves_selection_and_consumes_modal_clicks() {
    for scope in 0..4 {
        let mut fixture = HoverFixture::new();
        let overlay = fixture
            .app
            .world_mut()
            .spawn(vmux_contract::WindowOverlay)
            .id();
        if scope != 3 {
            fixture
                .app
                .world_mut()
                .entity_mut(overlay)
                .insert(vmux_ecs::KeyboardOwner);
        }
        if scope != 1 {
            let owner = if scope == 2 {
                fixture.app.world_mut().spawn(Window::default()).id()
            } else {
                fixture.window
            };
            fixture
                .app
                .world_mut()
                .entity_mut(overlay)
                .insert((HostWindow(owner), crate::window::WindowHost(owner)));
        }
        fixture.app.update();
        if scope >= 2 {
            assert_eq!(fixture.focused().stack, Some(fixture.left_stack));
            continue;
        }
        assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
        fixture.pointer(Vec2::new(401.0, 225.0), true);
        fixture.app.update();
        assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
        fixture.app.world_mut().entity_mut(overlay).despawn();
        fixture.app.update();
        assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
        fixture.pointer(Vec2::new(402.0, 225.0), false);
        fixture.app.update();
        assert_eq!(fixture.focused().stack, Some(fixture.left_stack));
    }
}

#[test]
fn nested_hover_updates_active_ancestors_and_focused_stack_in_one_frame() {
    let mut fixture = HoverFixture::new();
    assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
    fixture.app.update();
    assert_eq!(fixture.focused().pane, Some(fixture.left));
    assert_eq!(fixture.focused().stack, Some(fixture.left_stack));
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::Active>(fixture.left_branch)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::Active>(fixture.left)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::Active>(fixture.right)
            .is_none()
    );
}

#[test]
fn click_bypasses_control_hover_lock_and_cooldown() {
    let mut fixture = HoverFixture::new();
    fixture
        .app
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ControlLeft);
    fixture.app.update();
    assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.right)
        .insert(PaneHoverCooldown::default());
    fixture.pointer(Vec2::new(400.0, 225.0), true);
    fixture.app.update();
    assert_eq!(fixture.focused().stack, Some(fixture.left_stack));
}

#[test]
fn shift_holds_pointer_selection_and_does_not_replay_a_held_click() {
    for key in [KeyCode::ShiftLeft, KeyCode::ShiftRight] {
        let mut fixture = HoverFixture::new();
        fixture
            .app
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
        fixture.app.update();
        fixture.pointer(Vec2::new(400.0, 225.0), true);
        fixture.app.update();
        assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
        fixture.pointer(Vec2::new(400.0, 225.0), false);
        fixture.app.update();
        fixture
            .app
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(key);
        fixture.app.update();
        assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
        fixture.pointer(Vec2::new(401.0, 225.0), false);
        fixture.app.update();
        assert_eq!(fixture.focused().stack, Some(fixture.left_stack));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn native_shift_holds_selection_without_winit_modifier_events() {
    let mut fixture = HoverFixture::new();
    let shift = Some(KeyModifiers {
        shift: true,
        ..Default::default()
    });
    fixture.pointer_with_modifiers(Vec2::new(400.0, 225.0), false, shift);
    fixture.app.update();
    assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
    fixture.pointer_with_modifiers(Vec2::new(400.0, 225.0), true, shift);
    fixture.pointer_with_modifiers(Vec2::new(400.0, 225.0), false, Some(Default::default()));
    fixture.app.update();
    assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
    fixture.app.update();
    assert_eq!(fixture.focused().stack, Some(fixture.right_stack));
    fixture
        .app
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ShiftLeft);
    fixture.pointer_with_modifiers(Vec2::new(401.0, 225.0), false, Some(Default::default()));
    fixture.app.update();
    assert_eq!(fixture.focused().stack, Some(fixture.left_stack));
}

#[cfg(target_os = "macos")]
#[test]
fn quick_native_click_is_selected_after_release_without_an_intervening_frame() {
    let mut fixture = HoverFixture::new();
    fixture.pointer(Vec2::new(400.0, 225.0), true);
    fixture.pointer(Vec2::new(1200.0, 450.0), false);
    fixture.app.update();
    assert_eq!(fixture.focused().stack, Some(fixture.left_stack));
}

#[test]
fn hidden_tab_geometry_cannot_receive_pointer_focus() {
    let mut fixture = HoverFixture::new();
    let parent = fixture
        .app
        .world()
        .get::<ChildOf>(fixture.tab)
        .unwrap()
        .parent();
    let hidden_tab = fixture
        .app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(0), ChildOf(parent)))
        .id();
    fixture.app.world_mut().spawn((
        Pane,
        ChildOf(hidden_tab),
        ComputedNode {
            center: Vec2::new(400.0, 225.0),
            size: Vec2::new(800.0, 450.0),
            ..Default::default()
        },
    ));
    fixture.app.update();
    assert_eq!(fixture.focused().tab, Some(fixture.tab));
    assert_eq!(fixture.focused().stack, Some(fixture.left_stack));
}

#[test]
fn directional_focus_reaches_middle_pane_in_three_pane_row_regardless_of_mru() {
    let mut fixture = FocusFixture::selection();
    let tab = fixture
        .app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let row = fixture
        .app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let left = fixture.pane(row, Vec2::new(200.0, 450.0), Vec2::new(392.0, 892.0));
    let middle = fixture.pane(row, Vec2::new(600.0, 450.0), Vec2::new(392.0, 892.0));
    let right = fixture.pane(row, Vec2::new(1000.0, 450.0), Vec2::new(392.0, 892.0));

    fixture
        .app
        .world_mut()
        .entity_mut(middle)
        .insert(LastActivatedAt(1));
    fixture
        .app
        .world_mut()
        .entity_mut(right)
        .insert(LastActivatedAt(10));
    fixture
        .app
        .world_mut()
        .entity_mut(left)
        .insert(LastActivatedAt(20));

    fixture.select(PaneDirection::Right);
    let selected = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<crate::SelectRequest>>()
        .drain()
        .map(|req| req.pane)
        .collect::<Vec<_>>();
    assert_eq!(selected, vec![middle]);
}

#[test]
fn select_pane_last_toggles_between_current_and_previous_pane() {
    let mut fixture = FocusFixture::selection();
    let tab = fixture
        .app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let row = fixture
        .app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let left = fixture.pane(row, Vec2::new(200.0, 450.0), Vec2::new(392.0, 892.0));
    let right = fixture.pane(row, Vec2::new(600.0, 450.0), Vec2::new(392.0, 892.0));
    fixture
        .app
        .world_mut()
        .entity_mut(left)
        .insert(LastActivatedAt(10));
    fixture
        .app
        .world_mut()
        .entity_mut(right)
        .insert(LastActivatedAt(5));
    fixture.app.update();

    fixture
        .app
        .world_mut()
        .entity_mut(right)
        .insert(LastActivatedAt(20));
    fixture.app.update();

    let history = *fixture
        .app
        .world()
        .get::<super::LastFocusedPane>(tab)
        .expect("tab tracks last focused pane");
    assert_eq!(history.current, Some(right));
    assert_eq!(history.previous, Some(left));

    fixture
        .app
        .world_mut()
        .resource_mut::<Messages<FocusRequest>>()
        .write(FocusRequest {
            direction: None,
            last: true,
        });
    fixture.app.update();

    let selected = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<crate::SelectRequest>>()
        .drain()
        .map(|req| req.pane)
        .collect::<Vec<_>>();
    assert_eq!(selected, vec![left]);
}
