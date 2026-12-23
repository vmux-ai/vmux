use bevy::prelude::*;
use vmux_input::{PointerCapture, PointerTransition, WindowGesture};

use super::{
    WindowEffect, WindowGestureFinished, WindowInput, WindowInputKind, WindowInputPhase,
    WindowNativeDrag,
};
use crate::window_interaction::{TitlebarClick, WindowGestures, WindowTitlebarGesture};

pub(super) struct WindowInputGesturesPlugin;

impl Plugin for WindowInputGesturesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, gestures.in_set(WindowInputPhase::Gestures))
            .add_systems(PreUpdate, finish.in_set(WindowInputPhase::Finish));
    }
}

fn gestures(
    mut inputs: MessageReader<WindowInput>,
    mut window_gestures: WindowGestures,
    mut windows: Query<
        (
            &mut PointerCapture,
            &mut WindowGesture,
            &mut WindowNativeDrag,
            &vmux_input::PointerState,
        ),
        With<Window>,
    >,
    regions: vmux_browser::WindowDragRegions,
    mut effects: MessageWriter<WindowEffect>,
) {
    for input in inputs.read() {
        let Ok((mut capture, mut gesture, mut native_drag, pointer)) =
            windows.get_mut(input.window)
        else {
            continue;
        };
        if pointer.cancelled && !matches!(input.kind, WindowInputKind::Cancel) {
            continue;
        }
        let token = (input.token != 0).then_some(input.token);
        match input.kind {
            WindowInputKind::Cancel => {
                window_gestures.cancel(input.window);
                native_drag.0 = None;
                capture.claim.clear();
                gesture.live_resize = false;
            }
            WindowInputKind::LiveResizeStart => gesture.live_resize = true,
            WindowInputKind::LiveResizeEnd => gesture.live_resize = false,
            WindowInputKind::Down => {
                native_drag.0 = None;
                if window_gestures.begin_resize(
                    input.window,
                    input.frame,
                    input.cursor,
                    input.minimum,
                    input.fullscreen,
                ) {
                    capture.claim.claim(input.window, MouseButton::Left);
                    capture.consumed.extend(token);
                    gesture.live_resize = true;
                    continue;
                }
                if !regions.contains(input.window, input.position) {
                    window_gestures.forget_titlebar_click(input.window);
                    continue;
                }
                let count = window_gestures.count_titlebar_click(
                    input.window,
                    TitlebarClick {
                        at: input.timestamp,
                        x: input.position.x,
                        y: input.position.y,
                    },
                    input.interval,
                    8.0,
                );
                let kind = WindowTitlebarGesture::resolve(count, input.preference.as_deref());
                let frame = (kind == WindowTitlebarGesture::Zoom)
                    .then(|| window_gestures.toggle_zoom(input.window, input.frame, input.screen));
                capture.claim.claim(input.window, MouseButton::Left);
                capture.consumed.extend(token);
                if kind == WindowTitlebarGesture::Drag {
                    native_drag.0 = Some(input.token);
                }
                effects.write(WindowEffect {
                    window: input.window,
                    token: input.token,
                    gesture: kind,
                    frame,
                });
            }
            WindowInputKind::Drag | WindowInputKind::Up => {
                let up = matches!(input.kind, WindowInputKind::Up);
                if up {
                    native_drag.0 = None;
                }
                if let Some(frame) = window_gestures.drag_resize(
                    input.window,
                    input.cursor.x as f64,
                    input.cursor.y as f64,
                    up,
                ) {
                    capture.consumed.extend(token);
                    effects.write(WindowEffect {
                        window: input.window,
                        token: input.token,
                        gesture: WindowTitlebarGesture::Ignore,
                        frame: Some(frame),
                    });
                    if up {
                        capture.claim.release(MouseButton::Left);
                        gesture.live_resize = false;
                    }
                } else if capture.claim.owner == Some(input.window) {
                    capture.consumed.extend(token);
                    if up {
                        capture.claim.release(MouseButton::Left);
                    }
                }
            }
        }
    }
}

fn finish(
    mut events: MessageReader<WindowGestureFinished>,
    mut windows: Query<(
        &mut PointerCapture,
        &mut vmux_input::PointerState,
        &mut WindowNativeDrag,
    )>,
    mut updated: MessageWriter<vmux_input::PointerUpdated>,
) {
    for event in events.read() {
        let Ok((mut capture, mut pointer, mut native_drag)) = windows.get_mut(event.window) else {
            continue;
        };
        if native_drag.0 != Some(event.token) {
            continue;
        }
        capture.claim.release(MouseButton::Left);
        native_drag.0 = None;
        let mut input = vmux_input::PointerInput::buttons(event.window, event.buttons);
        input.native_token = event.token;
        let transition = PointerTransition::from((*pointer, input));
        *pointer = transition.state;
        updated.write(transition.updated);
    }
}
