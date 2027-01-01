use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
pub(super) use clipboard::SimulatorClipboard;
use clipboard::SimulatorClipboardInput;
use control::SimulatorControlPlugin;
use hid::HidKind;
pub(crate) use hid::{HidBroker, HidPrimitive, HidRequest};
use keyboard::AxeKeyboardStep;
pub(super) use keyboard::SimulatorKeyboard;
use vmux_ecs::Selected;

use super::attachment::Attempt;
use super::{
    ClipboardRequest, DevicePoints, HardwareButtonRequest, SimulatorInputSet, SimulatorPlugin,
    ViewSelector,
};
use crate::{
    ClipboardOperation, InputKeyRequest, InputModifiedKeyRequest, InputTextRequest, Touch,
    TouchPhase, TouchRequest,
};

mod clipboard;
mod control;
mod hid;
mod keyboard;
#[cfg(feature = "shortcuts")]
mod shortcut;

pub(super) struct SimulatorInputPlugin;

impl Plugin for SimulatorInputPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            PostUpdate,
            (DirectInputSet, ControlInputSet, DispatchInputSet)
                .chain()
                .in_set(SimulatorInputSet),
        )
        .configure_sets(
            PostUpdate,
            (DirectTouchSet, DirectKeySet, DirectControlSet)
                .chain()
                .in_set(DirectInputSet),
        )
        .add_message::<TouchRequest>()
        .add_message::<InputTextRequest>()
        .add_message::<InputKeyRequest>()
        .add_message::<InputModifiedKeyRequest>()
        .add_message::<SimulatorInputRequest>()
        .add_message::<ClipboardInputRequest>()
        .add_plugins(SimulatorControlPlugin)
        .add_systems(
            PostUpdate,
            apply_touch_requests
                .run_if(on_message::<TouchRequest>)
                .in_set(DirectTouchSet),
        )
        .add_systems(
            PostUpdate,
            (
                forward_text_requests.run_if(on_message::<InputTextRequest>),
                forward_key_requests.run_if(on_message::<InputKeyRequest>),
                forward_modified_key_requests.run_if(on_message::<InputModifiedKeyRequest>),
            )
                .chain()
                .in_set(DirectKeySet),
        )
        .add_systems(
            PostUpdate,
            (
                forward_button_requests.run_if(on_message::<HardwareButtonRequest>),
                forward_clipboard_requests.run_if(on_message::<ClipboardRequest>),
            )
                .chain()
                .in_set(DirectControlSet),
        )
        .add_systems(
            PostUpdate,
            (
                send_clipboard_requests.run_if(on_message::<ClipboardInputRequest>),
                send_key_requests.run_if(on_message::<SimulatorInputRequest>),
            )
                .chain()
                .in_set(DispatchInputSet),
        );
        #[cfg(feature = "shortcuts")]
        app.add_plugins(shortcut::SimulatorNativeKeyPlugin);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DirectInputSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DirectTouchSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DirectKeySet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DirectControlSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ControlInputSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DispatchInputSet;

#[derive(Message)]
struct SimulatorInputRequest {
    view: Option<Entity>,
    input: AxeKeyboardStep,
}

#[derive(Message)]
struct ClipboardInputRequest {
    view: Option<Entity>,
    input: SimulatorClipboardInput,
}

#[derive(Component, Default)]
pub(super) struct DeviceTouchSession {
    start: Option<(f32, f32)>,
    last: Option<(f32, f32)>,
    focus: Option<(f32, f32)>,
    dragging: bool,
}

impl DeviceTouchSession {
    const DRAG_THRESHOLD: f32 = 6.0;
}

fn apply_touch_requests(
    mut requests: MessageReader<TouchRequest>,
    mut attachments: Query<(&DevicePoints, &HidBroker, &mut DeviceTouchSession)>,
) {
    for request in requests.read() {
        let Ok((points, hid, mut session)) = attachments.get_mut(request.target) else {
            continue;
        };
        let touch = Touch {
            phase: request.phase,
            x: request.x,
            y: request.y,
        };
        let Some(point) = Option::from(TouchPoint(&touch, (points.0, points.1))) else {
            continue;
        };
        let mut hid_requests = Vec::new();
        match touch.phase {
            TouchPhase::Down => {
                if let Some(previous) = session.last {
                    hid_requests.push(HidRequest::from((HidKind::Up, previous, "--up", false)));
                }
                session.start = Some(point);
                session.last = Some(point);
                session.dragging = false;
                hid_requests.push(HidRequest::from((HidKind::Down, point, "--down", false)));
            }
            TouchPhase::Move => {
                let Some(start) = session.start else {
                    continue;
                };
                let distance = ((point.0 - start.0).powi(2) + (point.1 - start.1).powi(2)).sqrt();
                if !session.dragging && distance >= DeviceTouchSession::DRAG_THRESHOLD {
                    session.dragging = true;
                }
                session.last = Some(point);
                if session.dragging {
                    hid_requests.push(HidRequest::from((HidKind::Down, point, "--down", true)));
                }
            }
            TouchPhase::Up => {
                if session.start.take().is_none() {
                    continue;
                }
                if !session.dragging {
                    session.focus = Some(point);
                }
                session.last = None;
                hid_requests.push(HidRequest::from((HidKind::Up, point, "--up", false)));
                session.dragging = false;
            }
            TouchPhase::Cancel => {
                session.start = None;
                if let Some(last) = session.last.take() {
                    hid_requests.push(HidRequest::from((HidKind::Up, last, "--up", false)));
                }
                session.last = None;
                session.dragging = false;
            }
            TouchPhase::Tap => {
                session.start = None;
                session.last = None;
                session.focus = Some(point);
                session.dragging = false;
                hid_requests.push(HidRequest::from(point));
            }
        }
        for hid_request in hid_requests {
            if hid.sender.send(hid_request).is_err() {
                tracing::error!("simulator input worker stopped");
            }
        }
    }
}

struct TouchPoint<'a>(&'a Touch, (f32, f32));

impl From<TouchPoint<'_>> for Option<(f32, f32)> {
    fn from(TouchPoint(touch, points): TouchPoint<'_>) -> Self {
        if points.0 <= 0.0 || points.1 <= 0.0 {
            return None;
        }
        let max_x = (points.0 - 1.0).max(0.0);
        let max_y = (points.1 - 1.0).max(0.0);
        Some((
            touch.x.clamp(0.0, 1.0) * max_x,
            touch.y.clamp(0.0, 1.0) * max_y,
        ))
    }
}

fn forward_text_requests(
    mut requests: MessageReader<InputTextRequest>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
) {
    for request in requests.read() {
        inputs.write(SimulatorInputRequest {
            view: Some(request.target),
            input: AxeKeyboardStep::from(request.text.clone()),
        });
    }
}

fn forward_key_requests(
    mut requests: MessageReader<InputKeyRequest>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
) {
    for request in requests.read() {
        inputs.write(SimulatorInputRequest {
            view: Some(request.target),
            input: AxeKeyboardStep::from(request.code),
        });
    }
}

fn forward_modified_key_requests(
    mut requests: MessageReader<InputModifiedKeyRequest>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
) {
    for request in requests.read() {
        inputs.write(SimulatorInputRequest {
            view: Some(request.target),
            input: AxeKeyboardStep::from((request.code, request.modifiers)),
        });
    }
}

fn forward_button_requests(
    mut requests: MessageReader<HardwareButtonRequest>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
) {
    for request in requests.read() {
        inputs.write(SimulatorInputRequest {
            view: request.view,
            input: AxeKeyboardStep::from(request.button),
        });
    }
}

fn forward_clipboard_requests(
    mut requests: MessageReader<ClipboardRequest>,
    mut inputs: MessageWriter<ClipboardInputRequest>,
) {
    for request in requests.read() {
        let input = match request.operation {
            ClipboardOperation::Copy => SimulatorClipboardInput::Copy,
            ClipboardOperation::Cut => SimulatorClipboardInput::Cut,
            ClipboardOperation::Paste => SimulatorClipboardInput::Paste,
            ClipboardOperation::SelectAll => SimulatorClipboardInput::SelectAll,
        };
        inputs.write(ClipboardInputRequest {
            view: request.view,
            input,
        });
    }
}

fn send_clipboard_requests(
    mut requests: MessageReader<ClipboardInputRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<(Entity, &SimulatorClipboard, &HidBroker, &DeviceTouchSession)>,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let target = request
            .view
            .filter(|entity| attachments.contains(*entity))
            .or_else(|| {
                ViewSelector::from((
                    ViewSelector(active),
                    attachments.iter().map(|(entity, ..)| entity),
                ))
                .0
            });
        let Some(target) = target else {
            continue;
        };
        let Ok((_, clipboard, hid, touch)) = attachments.get(target) else {
            continue;
        };
        if request.input == SimulatorClipboardInput::SelectAll
            && let Some(point) = touch.focus
        {
            if hid.sender.send(HidRequest::from((point, 3u8))).is_err() {
                tracing::error!("simulator input worker stopped");
            }
            continue;
        }
        if clipboard.sender.send(request.input).is_err() {
            tracing::error!("simulator clipboard worker stopped");
        }
    }
}

fn send_key_requests(
    mut requests: MessageReader<SimulatorInputRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<(Entity, &SimulatorKeyboard), Without<Attempt>>,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let target = request
            .view
            .filter(|entity| attachments.contains(*entity))
            .or_else(|| {
                ViewSelector::from((
                    ViewSelector(active),
                    attachments.iter().map(|(entity, _)| entity),
                ))
                .0
            });
        let Some(target) = target else {
            continue;
        };
        let Ok((_, keyboard)) = attachments.get(target) else {
            continue;
        };
        if keyboard.sender.send(request.input.clone()).is_err() {
            tracing::error!("simulator keyboard worker stopped");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POINTS: (f32, f32) = (402.0, 874.0);

    #[test]
    fn the_centre_of_the_view_is_the_centre_of_the_device() {
        let touch = Touch {
            phase: TouchPhase::Move,
            x: 0.5,
            y: 0.5,
        };

        let point = Option::<(f32, f32)>::from(TouchPoint(&touch, POINTS)).expect("resolved");

        assert!((point.0 - 200.5).abs() < 0.01, "got {point:?}");
        assert!((point.1 - 436.5).abs() < 0.01, "got {point:?}");
    }

    #[test]
    fn fractions_outside_the_image_are_clamped_onto_it() {
        let touch = Touch {
            phase: TouchPhase::Down,
            x: -0.5,
            y: 2.0,
        };

        let point = Option::<(f32, f32)>::from(TouchPoint(&touch, POINTS)).expect("resolved");

        assert_eq!(point.0, 0.0);
        assert!((point.1 - (POINTS.1 - 1.0)).abs() < 0.01, "got {point:?}");
    }

    #[test]
    fn a_device_with_no_measured_point_size_has_no_gesture() {
        let touch = Touch {
            phase: TouchPhase::Down,
            x: 0.5,
            y: 0.5,
        };

        assert!(Option::<(f32, f32)>::from(TouchPoint(&touch, (0.0, 0.0))).is_none());
    }
}
