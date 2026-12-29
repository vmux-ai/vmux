use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use bevy_input::{keyboard::KeyboardInput, mouse::MouseWheel};
use bevy_transform::prelude::*;
use bevy_window::Window;
use bevy_winit::{EventLoopProxyWrapper, WinitUserEvent};
use vmux_api::BinEvent;
use vmux_api::command_bar::CommandBarUiState;
use vmux_cef::core::prelude::MessageLoopWake;
use vmux_cef::prelude::*;
use vmux_contract::layout::surface::{Browser, LayoutCef};
use vmux_contract::layout::window::FocusedWindow;
use vmux_contract::layout::{Header, LAYOUT_UI_STATE_ID, SideSheet};
use vmux_contract::overlay::{OverlayShownInline, OverlayState, WindowOverlay};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};

use crate::host::{
    CefPointerHitCheck, CefPointerHitRegions, LayoutFrameRateState, LayoutPointerCapture,
};
use crate::input::{
    CefHoverPosition, PointerDispatch, PointerEffect, PointerRegionsSyncSet, PointerSendSet,
    WindowPointerRegions,
};
use vmux_ecs::KeyboardOwner;
use vmux_ecs::input::{PointerCapture, PointerState, PointerUpdated};
use vmux_flex::prelude::*;

struct LayoutFrameRateDeadline;

pub(crate) struct FrameRatePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FrameRateStep {
    Activity,
    Sync,
}

impl Plugin for FrameRatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<LayoutFrameRateDeadline>::default())
            .add_message::<PointerUpdated>()
            .add_observer(request_layout_frame_burst)
            .configure_sets(
                Last,
                (FrameRateStep::Activity, FrameRateStep::Sync)
                    .chain()
                    .after(PointerRegionsSyncSet)
                    .before(PointerSendSet),
            )
            .add_systems(Update, cap_uncapped_webview)
            .add_systems(
                Last,
                (
                    (
                        refresh_layout_hover,
                        refresh_active_windowed_hover,
                        record_keyboard_activity,
                    )
                        .chain()
                        .in_set(FrameRateStep::Activity),
                    (sync_layout_cef, keep_asset_replies_moving)
                        .chain()
                        .in_set(FrameRateStep::Sync),
                ),
            );
    }
}

fn keep_asset_replies_moving(
    _pending: Populated<(), With<SchemeResponseHandle>>,
    If(proxy): If<Res<EventLoopProxyWrapper>>,
) {
    let _ = proxy.send_event(WinitUserEvent::WakeUp);
}

fn refresh_layout_hover(
    mut effects: MessageWriter<PointerDispatch>,
    pointers: Query<(
        &Window,
        &PointerState,
        &PointerCapture,
        Option<&CefPointerHitRegions>,
    )>,
    mut layouts: Populated<(Entity, &HostWindow, &mut CefHoverPosition), With<LayoutCef>>,
    captures: Query<(), (With<LayoutCef>, LayoutPointerCapture)>,
    suppress: Query<&SuppressPointerInput>,
) {
    let suppressed = suppress.iter().any(|state| state.0);
    for (layout, host, mut hover) in &mut layouts {
        let Ok((window, pointer, capture, regions)) = pointers.get(host.0) else {
            continue;
        };
        let owner = capture.claim.owner;
        let enabled =
            !suppressed && !pointer.cancelled && owner.is_none_or(|owner| owner == layout);
        let position = pointer
            .position_px
            .map(|position| position / window.resolution.scale_factor());
        let inside = enabled
            && (owner == Some(layout)
                || captures.contains(layout)
                || pointer.position_px.is_some_and(|position| {
                    regions.is_some_and(|regions| bool::from(CefPointerHitCheck(regions, position)))
                }));
        if hover.inside == inside && hover.position == position {
            continue;
        }
        if (inside || hover.inside)
            && let Some(position) = position.or(hover.position)
        {
            effects.write(PointerDispatch(PointerEffect::Move {
                target: layout,
                buttons: pointer.buttons,
                position,
                leave: !inside,
            }));
        }
        hover.inside = inside;
        hover.position = position;
    }
}

fn refresh_active_windowed_hover(
    mut effects: MessageWriter<PointerDispatch>,
    pointers: Query<(&PointerState, &PointerCapture)>,
    focused_window: FocusedWindow,
    overlay_surfaces: Query<
        (
            &Node,
            &Visibility,
            Has<KeyboardOwner>,
            Has<OverlayShownInline>,
        ),
        With<WindowOverlay>,
    >,
    mut active_q: Populated<
        (
            Entity,
            &Transform,
            &ComputedNode,
            Option<&HostWindow>,
            &mut CefHoverPosition,
        ),
        (
            With<Browser>,
            With<WebviewWindowed>,
            With<KeyboardOwner>,
            Without<LayoutCef>,
            Without<WindowOverlay>,
            Without<Header>,
            Without<SideSheet>,
        ),
    >,
) {
    for (entity, transform, frame, host, mut hover) in &mut active_q {
        let Some(window) = host.map(|host| host.0).or(focused_window.entity()) else {
            hover.position = None;
            continue;
        };
        let Ok((pointer, capture)) = pointers.get(window) else {
            hover.position = None;
            continue;
        };
        let rect = vmux_flex::NodeRect::from(frame);
        if OverlayState::from_surfaces(overlay_surfaces.iter()).owns_input()
            || capture.claim.owner.is_some_and(|owner| owner != entity)
            || transform.scale.x <= 1.0e-3
            || rect.is_empty()
        {
            hover.position = None;
            continue;
        }
        let Some(cursor) = pointer.position_px else {
            hover.position = None;
            continue;
        };
        let Some(position) = rect.local_point(cursor) else {
            hover.position = None;
            continue;
        };
        if hover.position == Some(position) {
            continue;
        }
        effects.write(PointerDispatch(PointerEffect::Move {
            target: entity,
            buttons: pointer.buttons,
            position,
            leave: false,
        }));
        hover.position = Some(position);
    }
}

fn cap_uncapped_webview(
    uncapped: Query<Entity, (With<WebviewSource>, Without<WebviewMaxFrameRate>)>,
    layouts: Query<Entity, (With<LayoutCef>, Without<LayoutFrameRateState>)>,
    hover: Query<Entity, (With<Browser>, Without<CefHoverPosition>)>,
    mut commands: Commands,
) {
    for entity in &hover {
        commands.entity(entity).insert(CefHoverPosition::default());
    }
    for entity in &uncapped {
        commands
            .entity(entity)
            .insert(WebviewMaxFrameRate(LayoutFrameRateState::PAGE_MAX));
    }
    for entity in &layouts {
        commands
            .entity(entity)
            .insert(LayoutFrameRateState::default());
    }
}

fn request_layout_frame_burst(
    trigger: On<BinHostEmitEvent>,
    mut layouts: Query<
        (&mut WebviewMaxFrameRate, Option<&mut LayoutFrameRateState>),
        With<LayoutCef>,
    >,
    browsers: NonSend<Browsers>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    wake_policy: Option<Res<MessageLoopWake>>,
) {
    if trigger.id() != LAYOUT_UI_STATE_ID && trigger.id() != CommandBarUiState::id() {
        return;
    }
    let Ok((mut cap, state)) = layouts.get_mut(trigger.webview()) else {
        return;
    };
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    cap.0 = LayoutFrameRateState::LAYOUT_ACTIVE;
    set_windowless_frame_rate(
        &browsers,
        &trigger.webview(),
        LayoutFrameRateState::LAYOUT_ACTIVE,
    );
    match state {
        Some(mut state) => state.last_emit = Some(now),
        None => {
            commands
                .entity(trigger.webview())
                .insert(LayoutFrameRateState {
                    last_emit: Some(now),
                    ..Default::default()
                });
        }
    }
    if let Some(clock) = clock.as_deref() {
        commands
            .entity(trigger.webview())
            .insert(Deadline::<LayoutFrameRateDeadline>::after(
                clock,
                LayoutFrameRateState::INPUT_BURST,
            ));
    }
    if let Some(proxy) = proxy {
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    }
    if let Some(wake_policy) = wake_policy {
        wake_policy.begin_interaction();
    }
}

#[derive(Clone, Copy)]
struct LayoutFrameRatePolicy {
    last_input: Option<Instant>,
    dragging: bool,
}

impl LayoutFrameRatePolicy {
    fn rate(self, now: Instant) -> i32 {
        if self.dragging
            || self.last_input.is_some_and(|last| {
                now.saturating_duration_since(last) < LayoutFrameRateState::INPUT_BURST
            })
        {
            LayoutFrameRateState::LAYOUT_ACTIVE
        } else {
            LayoutFrameRateState::LAYOUT_IDLE
        }
    }
}

fn record_keyboard_activity(
    mut key_events: PopulatedMessageReader<KeyboardInput>,
    pointers: Query<(), (With<PointerState>, With<WindowPointerRegions>)>,
    mut layout_q: Query<
        (&HostWindow, &mut LayoutFrameRateState),
        (With<LayoutCef>, With<KeyboardOwner>),
    >,
    focused_window: FocusedWindow,
    clock: Option<Res<Clock>>,
) {
    let keys = key_events
        .read()
        .map(|event| event.window)
        .collect::<Vec<_>>();
    let Some(focused) = focused_window.entity() else {
        return;
    };
    if !keys.contains(&focused) || !pointers.contains(focused) {
        return;
    }
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (host, mut state) in &mut layout_q {
        if host.0 == focused {
            state.last_input = Some(now);
        }
    }
}

fn sync_layout_cef(
    mut pointer_events: MessageReader<PointerUpdated>,
    mut wheel_events: MessageReader<MouseWheel>,
    pointers: Query<(&PointerState, &WindowPointerRegions)>,
    mut layout_q: Query<
        (
            Entity,
            &HostWindow,
            &mut WebviewMaxFrameRate,
            &mut LayoutFrameRateState,
            Option<&Deadline<LayoutFrameRateDeadline>>,
        ),
        With<LayoutCef>,
    >,
    focused_window: FocusedWindow,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let events = pointer_events.read().copied().collect::<Vec<_>>();
    let wheels = wheel_events
        .read()
        .map(|event| event.window)
        .collect::<Vec<_>>();
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, host, mut cap, mut state, deadline) in &mut layout_q {
        let focused = Some(host.0) == focused_window.entity();
        let (pointer, regions) = match pointers.get(host.0) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let inside = regions.layout;
        let button_changed = events
            .iter()
            .any(|event| event.window == host.0 && event.previous_buttons != event.buttons);
        let cursor_moved = events
            .iter()
            .any(|event| event.window == host.0 && event.motion);
        let wheel_changed = wheels.contains(&host.0);
        let any_pressed = pointer.buttons.left || pointer.buttons.right || pointer.buttons.middle;
        let native_changed = focused && {
            if pointer.sequence == state.native_sequence {
                false
            } else {
                state.native_sequence = pointer.sequence;
                true
            }
        };
        let input_changed = native_changed || cursor_moved || button_changed || wheel_changed;
        if focused && (inside || state.dragging_layout) && (button_changed || wheel_changed) {
            state.last_input = Some(now);
        }
        if focused {
            if !any_pressed {
                state.dragging_layout = false;
            } else if inside && input_changed {
                state.dragging_layout = true;
            }
        } else {
            state.dragging_layout = false;
        }
        let latest = state.last_input.max(state.last_emit);
        let target = if focused {
            LayoutFrameRatePolicy {
                last_input: latest,
                dragging: state.dragging_layout,
            }
            .rate(now)
        } else {
            LayoutFrameRateState::LAYOUT_IDLE
        };
        if cap.0 != target {
            cap.0 = target;
        }
        if focused && !state.dragging_layout && target == LayoutFrameRateState::LAYOUT_ACTIVE {
            if let Some(last) = latest
                && clock.is_some()
            {
                let due = last + LayoutFrameRateState::INPUT_BURST;
                if deadline.is_none_or(|current| current.at != due) {
                    commands
                        .entity(entity)
                        .insert(Deadline::<LayoutFrameRateDeadline>::at(due));
                }
            }
        } else if deadline.is_some() {
            commands
                .entity(entity)
                .remove::<Deadline<LayoutFrameRateDeadline>>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::command_bar::CommandBarOpenEvent;

    #[vmux_api::host_event]
    struct OtherEvent;

    #[vmux_api::host_event(Default, version = 11)]
    struct LayoutUiState;

    #[test]
    fn layout_frame_rate_bursts_after_input() {
        let now = Instant::now();
        assert_eq!(
            LayoutFrameRatePolicy {
                last_input: None,
                dragging: false,
            }
            .rate(now),
            LayoutFrameRateState::LAYOUT_IDLE
        );
        assert_eq!(
            LayoutFrameRatePolicy {
                last_input: Some(now),
                dragging: false,
            }
            .rate(now),
            LayoutFrameRateState::LAYOUT_ACTIVE
        );
        assert_eq!(
            LayoutFrameRatePolicy {
                last_input: None,
                dragging: true,
            }
            .rate(now),
            LayoutFrameRateState::LAYOUT_ACTIVE
        );
        assert_eq!(
            LayoutFrameRatePolicy {
                last_input: Some(now - LayoutFrameRateState::INPUT_BURST),
                dragging: false,
            }
            .rate(now),
            LayoutFrameRateState::LAYOUT_IDLE
        );
    }

    #[test]
    fn layout_host_emit_requests_frame_burst() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_observer(request_layout_frame_burst);
        app.world_mut().insert_non_send(Browsers::default());
        let wake_policy = MessageLoopWake::default();
        wake_policy.set_min_wake_interval(std::time::Duration::from_millis(250));
        app.insert_resource(wake_policy.clone());
        let other = app.world_mut().spawn_empty().id();
        app.world_mut()
            .trigger(BinHostEmitEvent::from_event(other, &OtherEvent));
        assert!(app.world().get::<LayoutFrameRateState>(other).is_none());

        let layout = app
            .world_mut()
            .spawn((
                LayoutCef,
                WebviewMaxFrameRate(LayoutFrameRateState::LAYOUT_IDLE),
            ))
            .id();
        app.world_mut()
            .trigger(BinHostEmitEvent::from_event(layout, &LayoutUiState));
        app.update();
        assert!(
            app.world()
                .get::<LayoutFrameRateState>(layout)
                .and_then(|state| state.last_emit)
                .is_some()
        );
        assert_eq!(
            app.world().get::<WebviewMaxFrameRate>(layout).unwrap().0,
            LayoutFrameRateState::LAYOUT_ACTIVE
        );
        assert_eq!(
            wake_policy.min_wake_interval(),
            std::time::Duration::from_millis(16)
        );

        app.world_mut()
            .entity_mut(layout)
            .insert(WebviewMaxFrameRate(LayoutFrameRateState::LAYOUT_IDLE));
        app.world_mut().trigger(BinHostEmitEvent::from_event(
            layout,
            &CommandBarUiState {
                snapshot: CommandBarOpenEvent::default(),
                ..Default::default()
            },
        ));
        assert_eq!(
            app.world().get::<WebviewMaxFrameRate>(layout).unwrap().0,
            LayoutFrameRateState::LAYOUT_ACTIVE
        );
    }
}
