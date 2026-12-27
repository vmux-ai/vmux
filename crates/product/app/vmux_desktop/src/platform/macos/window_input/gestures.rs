use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::prelude::*;
use bevy_window::prelude::*;
use vmux_input::{PointerCapture, PointerTransition, WindowGesture};

use super::super::window_interaction::{
    TitlebarClick, TitlebarClicks, WindowFrame, WindowResizeDrag, WindowTitlebarGesture, WindowZoom,
};
use super::plugin::{
    WindowEffect, WindowGestureFinished, WindowInput, WindowInputKind, WindowInputPhase,
    WindowNativeDrag,
};

pub(super) struct WindowInputGesturesPlugin;

impl Plugin for WindowInputGesturesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, gestures.in_set(WindowInputPhase::Gestures))
            .add_systems(PreUpdate, finish.in_set(WindowInputPhase::Finish));
    }
}

impl TryFrom<&WindowInput> for WindowResizeDrag {
    type Error = ();

    fn try_from(input: &WindowInput) -> Result<Self, Self::Error> {
        let edges = input.frame.resize_edges(
            input.cursor.x as f64,
            input.cursor.y as f64,
            WindowFrame::GRIP_PX,
        );
        if input.fullscreen || !edges.any() {
            return Err(());
        }
        Ok(Self {
            active: true,
            frame: input.frame,
            cursor_x: input.cursor.x as f64,
            cursor_y: input.cursor.y as f64,
            min_width: input.minimum.x as f64,
            min_height: input.minimum.y as f64,
            edges,
        })
    }
}

fn gestures(
    mut inputs: MessageReader<WindowInput>,
    mut windows: Query<
        (
            &mut PointerCapture,
            &mut WindowGesture,
            &mut WindowNativeDrag,
            &vmux_input::PointerState,
            &mut WindowResizeDrag,
            &mut TitlebarClicks,
            &mut WindowZoom,
        ),
        With<Window>,
    >,
    regions: vmux_browser::WindowDragRegions,
    mut effects: MessageWriter<WindowEffect>,
) {
    for input in inputs.read() {
        let Ok((
            mut capture,
            mut gesture,
            mut native_drag,
            pointer,
            mut resize,
            mut clicks,
            mut zoom,
        )) = windows.get_mut(input.window)
        else {
            continue;
        };
        if pointer.cancelled && !matches!(input.kind, WindowInputKind::Cancel) {
            continue;
        }
        let token = (input.token != 0).then_some(input.token);
        match input.kind {
            WindowInputKind::Cancel => {
                resize.active = false;
                clicks.0 = None;
                native_drag.0 = None;
                capture.claim.clear();
                gesture.live_resize = false;
            }
            WindowInputKind::LiveResizeStart => gesture.live_resize = true,
            WindowInputKind::LiveResizeEnd => gesture.live_resize = false,
            WindowInputKind::Down => {
                native_drag.0 = None;
                if let Ok(started) = WindowResizeDrag::try_from(input) {
                    *resize = started;
                    clicks.0 = None;
                    capture.claim.claim(input.window, MouseButton::Left);
                    capture.consumed.extend(token);
                    gesture.live_resize = true;
                    continue;
                }
                if !regions.contains(input.window, input.position) {
                    clicks.0 = None;
                    continue;
                }
                let click = TitlebarClick {
                    at: input.timestamp,
                    x: input.position.x,
                    y: input.position.y,
                };
                let count = click.count_in(&mut clicks.0, input.interval, 8.0);
                let kind = WindowTitlebarGesture::resolve(count, input.preference.as_deref());
                let frame = (kind == WindowTitlebarGesture::Zoom)
                    .then(|| WindowFrame::toggle_zoom(input.frame, input.screen, &mut zoom.0));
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
                if resize.active {
                    let frame = resize.frame.resized(
                        resize.edges,
                        input.cursor.x as f64 - resize.cursor_x,
                        input.cursor.y as f64 - resize.cursor_y,
                        resize.min_width,
                        resize.min_height,
                    );
                    if up {
                        resize.active = false;
                    }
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
