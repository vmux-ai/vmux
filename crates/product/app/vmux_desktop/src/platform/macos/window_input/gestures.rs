use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_input::prelude::*;
use bevy_window::prelude::*;
use vmux_browser::{DragPointQuery, PublishedWindowDragRegions};
use vmux_input::{PointerCapture, PointerState, PointerTransition, WindowGesture};

use super::super::window_interaction::{
    ResizeEdges, TitlebarClick, TitlebarClickCount, TitlebarClicks, WindowFrame, WindowResizeDrag,
    WindowTitlebarGesture, WindowZoom,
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
        let edges = ResizeEdges::from((
            input.frame,
            input.cursor.x as f64,
            input.cursor.y as f64,
            WindowFrame::GRIP_PX,
        ));
        if input.fullscreen || !bool::from(edges) {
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

#[derive(QueryData)]
#[query_data(mutable)]
struct GestureWindow {
    capture: &'static mut PointerCapture,
    gesture: &'static mut WindowGesture,
    native_drag: &'static mut WindowNativeDrag,
    pointer: &'static PointerState,
    resize: &'static mut WindowResizeDrag,
    clicks: &'static mut TitlebarClicks,
    zoom: &'static mut WindowZoom,
}

fn gestures(
    mut inputs: MessageReader<WindowInput>,
    mut windows: Query<GestureWindow, With<Window>>,
    drag_regions: Query<&PublishedWindowDragRegions>,
    mut effects: MessageWriter<WindowEffect>,
) {
    for input in inputs.read() {
        let Ok(mut w) = windows.get_mut(input.window) else {
            continue;
        };
        if w.pointer.cancelled && !matches!(input.kind, WindowInputKind::Cancel) {
            continue;
        }
        let token = (input.token != 0).then_some(input.token);
        match input.kind {
            WindowInputKind::Cancel => {
                w.resize.active = false;
                w.clicks.0 = None;
                w.native_drag.0 = None;
                w.capture.claim = Default::default();
                w.gesture.live_resize = false;
            }
            WindowInputKind::LiveResizeStart => w.gesture.live_resize = true,
            WindowInputKind::LiveResizeEnd => w.gesture.live_resize = false,
            WindowInputKind::Down => {
                w.native_drag.0 = None;
                if let Ok(started) = WindowResizeDrag::try_from(input) {
                    *w.resize = started;
                    w.clicks.0 = None;
                    w.capture.claim = (w.capture.claim, input.window, MouseButton::Left).into();
                    w.capture.consumed.extend(token);
                    w.gesture.live_resize = true;
                    continue;
                }
                let draggable = drag_regions.iter().next().is_some_and(|regions| {
                    bool::from(DragPointQuery(
                        regions,
                        input.window,
                        input.position.x,
                        input.position.y,
                    ))
                });
                if !draggable {
                    w.clicks.0 = None;
                    continue;
                }
                let click = TitlebarClick {
                    at: input.timestamp,
                    x: input.position.x,
                    y: input.position.y,
                };
                let count =
                    TitlebarClickCount::from((click, &mut w.clicks.0, input.interval, 8.0)).0;
                let kind = WindowTitlebarGesture::from((count, input.preference.as_deref()));
                let frame = (kind == WindowTitlebarGesture::Zoom)
                    .then(|| WindowFrame::from((input.frame, input.screen, &mut w.zoom.0)));
                w.capture.claim = (w.capture.claim, input.window, MouseButton::Left).into();
                w.capture.consumed.extend(token);
                if kind == WindowTitlebarGesture::Drag {
                    w.native_drag.0 = Some(input.token);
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
                    w.native_drag.0 = None;
                }
                if w.resize.active {
                    let frame = WindowFrame::from((
                        w.resize.frame,
                        w.resize.edges,
                        input.cursor.x as f64 - w.resize.cursor_x,
                        input.cursor.y as f64 - w.resize.cursor_y,
                        w.resize.min_width,
                        w.resize.min_height,
                    ));
                    if up {
                        w.resize.active = false;
                        w.capture.claim = (w.capture.claim, MouseButton::Left).into();
                        w.gesture.live_resize = false;
                    }
                    w.capture.consumed.extend(token);
                    effects.write(WindowEffect {
                        window: input.window,
                        token: input.token,
                        gesture: WindowTitlebarGesture::Ignore,
                        frame: Some(frame),
                    });
                } else if w.capture.claim.owner == Some(input.window) {
                    w.capture.consumed.extend(token);
                    if up {
                        w.capture.claim = (w.capture.claim, MouseButton::Left).into();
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
        &mut PointerState,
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
        capture.claim = (capture.claim, MouseButton::Left).into();
        native_drag.0 = None;
        let mut input = vmux_input::PointerInput::from((event.window, event.buttons));
        input.native_token = event.token;
        let transition = PointerTransition::from((*pointer, input));
        *pointer = transition.state;
        updated.write(transition.updated);
    }
}
