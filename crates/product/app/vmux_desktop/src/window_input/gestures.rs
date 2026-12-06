use bevy::prelude::*;
use vmux_input::{PointerCapture, PointerCaptureMut, PointerStateMut, WindowGesture};

use super::{
    WindowEffect, WindowGestureFinished, WindowInput, WindowInputKind, WindowInputPhase,
    WindowNativeDrag,
};
use crate::window_interaction::{
    TitlebarClick, TitlebarClicks, TitlebarClicksControl, WindowResizeDrag,
    WindowResizeDragControl, WindowTitlebarGesture, WindowZoom, WindowZoomControl,
};

pub(super) struct WindowInputGesturesPlugin;

impl Plugin for WindowInputGesturesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, gestures.in_set(WindowInputPhase::Gestures))
            .add_systems(PreUpdate, finish.in_set(WindowInputPhase::Finish));
    }
}

fn gestures(
    mut inputs: MessageReader<WindowInput>,
    mut windows: Query<
        (
            &mut WindowResizeDrag,
            &mut TitlebarClicks,
            &mut WindowZoom,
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
        let Ok((
            mut resize,
            mut clicks,
            mut zoom,
            mut capture,
            mut gesture,
            mut native_drag,
            pointer,
        )) = windows.get_mut(input.window)
        else {
            continue;
        };
        if pointer.cancelled && !matches!(input.kind, WindowInputKind::Cancel) {
            continue;
        }
        let mut capture = PointerCaptureMut(&mut capture);
        match input.kind {
            WindowInputKind::Cancel => {
                resize.active = false;
                native_drag.0 = None;
                TitlebarClicksControl(&mut clicks).forget();
                capture.clear();
                gesture.live_resize = false;
            }
            WindowInputKind::LiveResizeStart => gesture.live_resize = true,
            WindowInputKind::LiveResizeEnd => gesture.live_resize = false,
            WindowInputKind::Down => {
                native_drag.0 = None;
                if WindowResizeDragControl(&mut resize).begin(
                    input.frame,
                    input.cursor,
                    input.minimum,
                    input.fullscreen,
                ) {
                    capture.claim(input.window, MouseButton::Left);
                    capture.consume(input.token);
                    gesture.live_resize = true;
                    TitlebarClicksControl(&mut clicks).forget();
                    continue;
                }
                if !regions.contains(input.window, input.position) {
                    TitlebarClicksControl(&mut clicks).forget();
                    continue;
                }
                let count = TitlebarClicksControl(&mut clicks).count(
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
                    .then(|| WindowZoomControl(&mut zoom).toggled(input.frame, input.screen));
                capture.claim(input.window, MouseButton::Left);
                capture.consume(input.token);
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
                    capture.consume(input.token);
                    let frame = WindowResizeDragControl(&mut resize)
                        .resized_frame(input.cursor.x as f64, input.cursor.y as f64);
                    effects.write(WindowEffect {
                        window: input.window,
                        token: input.token,
                        gesture: WindowTitlebarGesture::Ignore,
                        frame: Some(frame),
                    });
                    if up {
                        resize.active = false;
                        capture.release(MouseButton::Left);
                        gesture.live_resize = false;
                    }
                } else if capture.owner() == Some(input.window) {
                    capture.consume(input.token);
                    if up {
                        capture.release(MouseButton::Left);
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
        PointerCaptureMut(&mut capture).release(MouseButton::Left);
        native_drag.0 = None;
        let mut input = vmux_input::PointerInput::buttons(event.window, event.buttons);
        input.native_token = event.token;
        updated.write(PointerStateMut(&mut pointer).update(input));
    }
}
