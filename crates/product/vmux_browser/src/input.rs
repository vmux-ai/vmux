use std::time::{Duration, Instant};

use crate::host::{
    CefPointerHitCheck, CefPointerHitRect, CefPointerHitRegions, LayoutPointerCapture,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use bevy_input::prelude::*;
use bevy_input::{
    ButtonState,
    keyboard::KeyboardInput,
    mouse::{MouseButtonInput, MouseWheel},
};
use bevy_math::prelude::*;
use bevy_window::Window;
use vmux_cef::core::prelude::NativeMouseButtons;
use vmux_cef::prelude::*;
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::layout::surface::{Browser, LayoutCef};
use vmux_contract::layout::window::WindowHierarchy;
use vmux_contract::layout::{
    ClampedSideSheetWidth, HEADER_HEIGHT_PX, Header, LayoutHidden, LayoutOverlayActive,
    LayoutOverlayDismissRequest, LayoutOverlayKind, LayoutSettings, Open, SIDE_SHEET_WIDTH_PX,
    SideSheet, ZenPeek,
};
use vmux_contract::overlay::{OverlayShownInline, OverlayState, WindowOverlay};
use vmux_ecs::input::{PointerButtons, PointerCapture, PointerState, PointerUpdated};
use vmux_ecs::time::Clock;
use vmux_ecs::{KeyboardOwner, PointerSet};
use vmux_flex::prelude::{ComputedNode, Node, Visibility};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PointerRoutePhase {
    Prepare,
    Forward,
    Project,
}

pub(crate) struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerUpdated>()
            .add_message::<PointerDispatch>()
            .configure_sets(
                Update,
                (
                    PointerRoutePhase::Prepare,
                    PointerRoutePhase::Forward,
                    PointerRoutePhase::Project,
                )
                    .chain()
                    .in_set(PointerSet::Route),
            )
            .add_systems(
                Update,
                (initialize, ApplyDeferred, sync_pointer_regions)
                    .chain()
                    .in_set(PointerRoutePhase::Prepare),
            )
            .add_systems(Update, forward.in_set(PointerRoutePhase::Forward))
            .add_systems(Update, project.in_set(PointerRoutePhase::Project))
            .add_systems(PreUpdate, log_command_bar_keyboard)
            .add_systems(
                Update,
                (track_pointer_interaction, track_keyboard_interaction),
            )
            .add_systems(
                Last,
                sync_pointer_regions
                    .in_set(PointerRegionsSyncSet)
                    .before(PointerSet::Publish),
            )
            .add_systems(Last, project.in_set(PointerSet::Publish))
            .add_systems(Last, send.in_set(PointerSendSet).after(PointerSet::Publish));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PointerRegionsSyncSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PointerSendSet;

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct WindowPointerRegions {
    pub layout: bool,
    pub windowed: bool,
}

#[derive(Component, Default)]
pub(crate) struct CefHoverPosition {
    pub(crate) position: Option<Vec2>,
    pub(crate) inside: bool,
}

pub(crate) enum PointerEffect {
    Move {
        target: Entity,
        buttons: PointerButtons,
        position: Vec2,
        leave: bool,
    },
    Button {
        target: Entity,
        position: Vec2,
        button: PointerButton,
        released: bool,
    },
}

#[derive(Message)]
pub(crate) struct PointerDispatch(pub(crate) PointerEffect);

fn initialize(
    windows: Query<Entity, (With<Window>, Without<WindowPointerRegions>)>,
    hit_regions: Query<Entity, (With<Window>, Without<CefPointerHitRegions>)>,
    layouts: Query<Entity, (With<LayoutCef>, Without<CefHoverPosition>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands
            .entity(window)
            .insert(WindowPointerRegions::default());
    }
    for window in &hit_regions {
        commands
            .entity(window)
            .insert(CefPointerHitRegions::default());
    }
    for layout in &layouts {
        commands.entity(layout).insert(CefHoverPosition::default());
    }
}

fn sync_pointer_regions(
    rows: Query<
        (
            Entity,
            Option<&Header>,
            Option<&SideSheet>,
            &Node,
            &ComputedNode,
            Option<&Visibility>,
            Has<Open>,
        ),
        Or<(With<Header>, With<SideSheet>)>,
    >,
    peeks: Query<(&Window, &ZenPeek), With<LayoutHidden>>,
    settings: Query<&LayoutSettings>,
    hierarchy: WindowHierarchy,
    mut windows: Query<(Entity, &mut CefPointerHitRegions), With<Window>>,
) {
    let sheet_w = settings
        .iter()
        .next()
        .map(|s| ClampedSideSheetWidth::from(s.side_sheet.width).0)
        .unwrap_or(SIDE_SHEET_WIDTH_PX);
    for (window, mut regions) in &mut windows {
        regions.rects.clear();
        regions.peek_header_px = None;
        regions.peek_side_sheet_px = None;
        for (entity, header, side_sheet, node, rect, visibility, open) in &rows {
            if hierarchy.get(entity) != Some(window) {
                continue;
            }
            let hit = CefPointerHitRect::from((header, side_sheet, node, rect, visibility, open));
            if hit.interactive {
                regions.rects.push(hit);
            }
        }
        if let Ok((win, peek)) = peeks.get(window) {
            let scale = win.resolution.scale_factor();
            if scale.is_finite() && scale > 0.0 {
                if peek.header {
                    regions.peek_header_px = Some(HEADER_HEIGHT_PX * scale);
                }
                if peek.side_sheet {
                    regions.peek_side_sheet_px = Some(sheet_w * scale);
                }
            }
        }
    }
}

struct ButtonDispatch {
    layout: Entity,
    effects: Vec<PointerEffect>,
    dismiss: bool,
}

impl Command for ButtonDispatch {
    type Out = ();

    fn apply(self, world: &mut World) {
        if self.dismiss {
            world.trigger(LayoutOverlayDismissRequest {
                layout: self.layout,
            });
        }
        for effect in self.effects {
            world.write_message(PointerDispatch(effect));
        }
    }
}

impl<'a>
    From<(
        &'a PointerUpdated,
        Entity,
        Vec2,
        (bool, bool, bool, bool),
        &'a mut PointerCapture,
    )> for ButtonDispatch
{
    fn from(
        input: (
            &'a PointerUpdated,
            Entity,
            Vec2,
            (bool, bool, bool, bool),
            &'a mut PointerCapture,
        ),
    ) -> Self {
        let (event, layout, position, (in_region, inside, suppressed, dismisses), capture) = input;
        let mut effects = Vec::new();
        let mut dismiss = false;
        for (button, native, before, after) in [
            (
                MouseButton::Left,
                PointerButton::Primary,
                event.previous_buttons.left,
                event.buttons.left,
            ),
            (
                MouseButton::Right,
                PointerButton::Secondary,
                event.previous_buttons.right,
                event.buttons.right,
            ),
            (
                MouseButton::Middle,
                PointerButton::Middle,
                event.previous_buttons.middle,
                event.buttons.middle,
            ),
        ] {
            if before == after {
                continue;
            }
            if after && !suppressed && dismisses && !in_region {
                dismiss = true;
            }
            if after && inside {
                capture.claim = (capture.claim, layout, button).into();
            }
            if inside
                || capture.claim.owner == Some(layout)
                || (event.cancelled && event.capture_owner == Some(layout))
            {
                effects.push(PointerEffect::Move {
                    target: layout,
                    buttons: event.buttons,
                    position,
                    leave: !inside,
                });
                effects.push(PointerEffect::Button {
                    target: layout,
                    position,
                    button: native,
                    released: !after,
                });
            }
            if !after {
                capture.claim = (capture.claim, button).into();
            }
        }
        Self {
            layout,
            effects,
            dismiss,
        }
    }
}

fn forward(
    mut events: PopulatedMessageReader<PointerUpdated>,
    mut windows: Query<(&Window, &mut PointerCapture, Option<&CefPointerHitRegions>)>,
    suppress: Query<&SuppressPointerInput>,
    mut layouts: Query<
        (
            Entity,
            &HostWindow,
            &mut CefHoverPosition,
            Option<&LayoutOverlayActive>,
        ),
        With<LayoutCef>,
    >,
    captures: Query<(), (With<LayoutCef>, LayoutPointerCapture)>,
    mut effects: MessageWriter<PointerDispatch>,
    mut commands: Commands,
) {
    for event in events.read() {
        let Ok((window, mut capture, regions)) = windows.get_mut(event.window) else {
            continue;
        };
        if (event.native_token != 0 && capture.consumed.contains(&event.native_token))
            || capture.suppressed.contains(&event.sequence)
        {
            continue;
        }
        let Some(position) = event.position_px else {
            continue;
        };
        let scale = window.resolution.scale_factor();
        if !scale.is_finite() || scale <= 0.0 {
            continue;
        }
        let position = position / scale;
        let Some((layout, _, mut hover, active_overlays)) = layouts
            .iter_mut()
            .find(|(_, host, _, _)| host.0 == event.window)
        else {
            continue;
        };
        let suppressed = suppress.iter().any(|state| state.0);
        let in_region = regions
            .is_some_and(|regions| bool::from(CefPointerHitCheck(regions, position * scale)));
        let inside = !suppressed
            && !event.cancelled
            && (capture.claim.owner == Some(layout) || captures.contains(layout) || in_region);
        if (event.motion || (event.cancelled && hover.inside)) && (inside || hover.inside) {
            effects.write(PointerDispatch(PointerEffect::Move {
                target: layout,
                buttons: event.buttons,
                position,
                leave: !inside,
            }));
            hover.position = Some(position);
        }
        hover.inside = inside;
        if inside || capture.claim.owner == Some(layout) {
            capture.routed.push(event.sequence);
        }
        let dismisses = active_overlays.is_some_and(|active| {
            !active
                .0
                .values()
                .any(|kind| *kind == LayoutOverlayKind::Popover)
        });
        commands.queue(ButtonDispatch::from((
            event,
            layout,
            position,
            (in_region, inside, suppressed, dismisses),
            &mut *capture,
        )));
        if suppressed || event.cancelled {
            capture.claim = Default::default();
        }
    }
}

fn send(mut effects: PopulatedMessageReader<PointerDispatch>, browsers: NonSend<Browsers>) {
    for effect in effects.read() {
        match effect.0 {
            PointerEffect::Move {
                target,
                buttons,
                position,
                leave,
            } => send_native_mouse_move(
                &browsers,
                &target,
                NativeMouseButtons {
                    left: buttons.left,
                    right: buttons.right,
                    middle: buttons.middle,
                },
                position,
                leave,
            ),
            PointerEffect::Button {
                target,
                position,
                button,
                released,
            } => send_mouse_click(&browsers, &target, position, button, released),
        }
    }
}

fn project(
    mut windows: Populated<(
        Entity,
        &PointerState,
        &mut WindowPointerRegions,
        Option<&CefPointerHitRegions>,
    )>,
    layouts: Query<(Entity, &HostWindow), With<LayoutCef>>,
    captures: Query<(), (With<LayoutCef>, LayoutPointerCapture)>,
    pages: Query<
        (Entity, &ComputedNode, Option<&Visibility>),
        (With<Browser>, With<WebviewWindowed>, Without<LayoutCef>),
    >,
    hierarchy: WindowHierarchy,
    suppress: Query<&SuppressPointerInput>,
) {
    let suppressed = suppress.iter().any(|state| state.0);
    for (window, pointer, mut state, regions) in &mut windows {
        let layout = layouts
            .iter()
            .find_map(|(layout, host)| (host.0 == window).then_some(layout));
        let position = pointer.position_px;
        state.layout = !suppressed
            && (layout.is_some_and(|layout| captures.contains(layout))
                || position.is_some_and(|position| {
                    regions.is_some_and(|regions| bool::from(CefPointerHitCheck(regions, position)))
                }));
        state.windowed = false;
        if let Some(position) = position {
            for (page, frame, visibility) in &pages {
                if hierarchy.get(page) == Some(window)
                    && !matches!(visibility, Some(Visibility::Hidden))
                    && bool::from(vmux_flex::NodeRectPoint(
                        vmux_flex::NodeRect::from(frame),
                        position,
                    ))
                {
                    state.windowed = true;
                    break;
                }
            }
        }
    }
}

fn log_command_bar_keyboard(
    mut events: PopulatedMessageReader<KeyboardInput>,
    overlay_surfaces: Query<
        (
            &Node,
            &Visibility,
            Has<KeyboardOwner>,
            Has<OverlayShownInline>,
        ),
        With<WindowOverlay>,
    >,
) {
    if overlay_surfaces.iter().collect::<OverlayState>() == OverlayState::Closed {
        return;
    }
    for event in events.read() {
        if event.state == ButtonState::Pressed {
            bevy_log::info!(key = ?event.key_code, repeat = event.repeat, "command bar keyboard received");
        }
    }
}

pub(crate) const RECENT_INTERACTION_WINDOW: Duration = Duration::from_secs(2);

#[derive(Component)]
pub(crate) struct RecentBrowserInteraction {
    pub(crate) at: Instant,
}

impl Default for RecentBrowserInteraction {
    fn default() -> Self {
        Self {
            at: Clock::real().now(),
        }
    }
}

fn track_pointer_interaction(
    mut mouse_buttons: MessageReader<MouseButtonInput>,
    mut mouse_wheels: MessageReader<MouseWheel>,
    focus: FocusedStack,
    browsers: Query<&ChildOf, With<Browser>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let mut mouse_pressed = false;
    for event in mouse_buttons.read() {
        mouse_pressed |= event.state == ButtonState::Pressed;
    }
    let mouse_wheel = mouse_wheels.read().count() > 0;
    if !mouse_pressed && !mouse_wheel {
        return;
    }
    let Some(stack) = focus.stack else { return };
    if browsers.iter().any(|child_of| child_of.get() == stack) {
        let interaction = match clock.as_deref() {
            Some(clock) => RecentBrowserInteraction { at: clock.now() },
            None => RecentBrowserInteraction::default(),
        };
        commands.entity(stack).insert(interaction);
    }
}

fn track_keyboard_interaction(
    mut keyboard: PopulatedMessageReader<KeyboardInput>,
    focus: FocusedStack,
    browsers: Query<&ChildOf, With<Browser>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let mut key_pressed = false;
    for event in keyboard.read() {
        key_pressed |= event.state == ButtonState::Pressed;
    }
    if !key_pressed {
        return;
    }
    let Some(stack) = focus.stack else { return };
    if browsers.iter().any(|child_of| child_of.get() == stack) {
        let interaction = match clock.as_deref() {
            Some(clock) => RecentBrowserInteraction { at: clock.now() },
            None => RecentBrowserInteraction::default(),
        };
        commands.entity(stack).insert(interaction);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use vmux_ecs::input::{PointerInput, PointerTransition};
    use vmux_ecs::time::TimePlugin as VmuxTimePlugin;

    #[derive(Resource, Default)]
    struct Dismissals(usize);

    fn record(_event: On<LayoutOverlayDismissRequest>, mut dismissals: ResMut<Dismissals>) {
        dismissals.0 += 1;
    }

    #[test]
    fn consumed_pointer_sequences_do_not_click_cef_after_capture_release() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            bevy_input::InputPlugin,
            InputPlugin,
        ))
        .init_non_send::<Browsers>();
        app.world_mut().spawn(SuppressPointerInput::default());
        let window = app
            .world_mut()
            .spawn((
                Window::default(),
                PointerState::default(),
                PointerCapture::default(),
                vmux_ecs::Active,
            ))
            .id();
        app.world_mut().spawn((
            LayoutCef,
            HostWindow(window),
            LayoutOverlayActive::from(("test", LayoutOverlayKind::Panel)),
        ));
        app.update();
        for (suppressed, expected_clicks) in [(false, 2), (true, 0)] {
            for pressed in [true, false] {
                let transition = PointerTransition::from((
                    *app.world().get::<PointerState>(window).unwrap(),
                    PointerInput::from((
                        window,
                        Vec2::new(400.0, 300.0),
                        PointerButtons {
                            left: pressed,
                            ..Default::default()
                        },
                        false,
                    )),
                ));
                *app.world_mut().get_mut::<PointerState>(window).unwrap() = transition.state;
                let event = transition.updated;
                if suppressed {
                    app.world_mut()
                        .get_mut::<PointerCapture>(window)
                        .unwrap()
                        .suppressed
                        .push(event.sequence);
                }
                app.world_mut().write_message(event);
            }
            app.update();
            let clicks = app
                .world_mut()
                .resource_mut::<Messages<PointerDispatch>>()
                .drain()
                .filter(|effect| matches!(effect.0, PointerEffect::Button { .. }))
                .count();
            assert_eq!(clicks, expected_clicks);
        }
    }

    #[test]
    fn captured_layout_receives_outside_motion_and_idle_cancel_emits_leave() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            bevy_input::InputPlugin,
            VmuxTimePlugin,
            InputPlugin,
            crate::frame_rate::FrameRatePlugin,
        ))
        .init_non_send::<Browsers>();
        app.world_mut().spawn(SuppressPointerInput::default());
        let window = app
            .world_mut()
            .spawn((
                Window::default(),
                PointerState::default(),
                PointerCapture::default(),
            ))
            .id();
        let layout = app.world_mut().spawn((LayoutCef, HostWindow(window))).id();
        app.update();
        let mut capture = app.world_mut().get_mut::<PointerCapture>(window).unwrap();
        capture.claim = (capture.claim, layout, MouseButton::Left).into();
        for position in [Vec2::new(400.0, 300.0), Vec2::new(600.0, 500.0)] {
            let transition = PointerTransition::from((
                *app.world().get::<PointerState>(window).unwrap(),
                PointerInput::from((
                    window,
                    position,
                    PointerButtons {
                        left: true,
                        ..Default::default()
                    },
                    true,
                )),
            ));
            *app.world_mut().get_mut::<PointerState>(window).unwrap() = transition.state;
            let event = transition.updated;
            app.world_mut().write_message(event);
            app.update();
            let effects = app
                .world_mut()
                .resource_mut::<Messages<PointerDispatch>>()
                .drain()
                .collect::<Vec<_>>();
            assert!(effects.iter().any(|effect| matches!(
                effect.0,
                PointerEffect::Move {
                    target,
                    position: actual,
                    leave: false,
                    ..
                } if target == layout && actual == position
            )));
            assert!(app.world().get::<CefHoverPosition>(layout).unwrap().inside);
        }
        app.world_mut()
            .get_mut::<PointerCapture>(window)
            .unwrap()
            .claim = Default::default();
        app.world_mut()
            .entity_mut(layout)
            .insert(LayoutOverlayActive::from((
                "test",
                LayoutOverlayKind::Panel,
            )));
        let transition = PointerTransition::from((
            *app.world().get::<PointerState>(window).unwrap(),
            PointerInput::from((
                window,
                Vec2::new(600.0, 500.0),
                PointerButtons::default(),
                true,
            )),
        ));
        *app.world_mut().get_mut::<PointerState>(window).unwrap() = transition.state;
        let event = transition.updated;
        app.world_mut().write_message(event);
        app.update();
        app.world_mut()
            .resource_mut::<Messages<PointerDispatch>>()
            .clear();
        let transition = PointerTransition::from((
            *app.world().get::<PointerState>(window).unwrap(),
            PointerInput {
                cancelled: true,
                ..PointerInput::from((window, PointerButtons::default()))
            },
        ));
        *app.world_mut().get_mut::<PointerState>(window).unwrap() = transition.state;
        let event = transition.updated;
        app.world_mut().write_message(event);
        app.update();
        let effects = app
            .world_mut()
            .resource_mut::<Messages<PointerDispatch>>()
            .drain()
            .collect::<Vec<_>>();
        assert!(matches!(
            effects.as_slice(),
            [PointerDispatch(PointerEffect::Move { target, leave: true, .. })] if *target == layout
        ));
        assert!(!app.world().get::<CefHoverPosition>(layout).unwrap().inside);
    }

    #[test]
    fn native_background_clicks_leave_popover_items_to_their_dom_handlers() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            bevy_input::InputPlugin,
            InputPlugin,
        ))
        .add_message::<bevy_window::CursorMoved>()
        .add_message::<bevy_window::WindowFocused>()
        .init_resource::<Dismissals>()
        .init_non_send::<Browsers>()
        .add_observer(record);
        app.world_mut().spawn(SuppressPointerInput::default());
        let window = app
            .world_mut()
            .spawn((
                Window::default(),
                PointerState::default(),
                PointerCapture::default(),
                vmux_ecs::Active,
            ))
            .id();
        let layout = app.world_mut().spawn((LayoutCef, HostWindow(window))).id();
        for (kind, expected) in [
            (LayoutOverlayKind::Popover, 0),
            (LayoutOverlayKind::Panel, 1),
        ] {
            app.world_mut()
                .entity_mut(layout)
                .insert(LayoutOverlayActive::from(("test", kind)));
            for buttons in [
                PointerButtons::default(),
                PointerButtons {
                    left: true,
                    ..Default::default()
                },
            ] {
                let transition = PointerTransition::from((
                    *app.world().get::<PointerState>(window).unwrap(),
                    PointerInput::from((window, Vec2::new(400.0, 300.0), buttons, true)),
                ));
                *app.world_mut().get_mut::<PointerState>(window).unwrap() = transition.state;
                app.world_mut().write_message(transition.updated);
                app.update();
            }
            assert_eq!(app.world().resource::<Dismissals>().0, expected);
        }
        let transition = PointerTransition::from((
            *app.world().get::<PointerState>(window).unwrap(),
            PointerInput::from((
                window,
                Vec2::new(400.0, 300.0),
                PointerButtons::default(),
                true,
            )),
        ));
        *app.world_mut().get_mut::<PointerState>(window).unwrap() = transition.state;
        app.world_mut().write_message(transition.updated);
    }
}
