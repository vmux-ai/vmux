use super::attachment::Attempt;
use super::{
    ActiveSimulatorView, DevicePoints, HardwareButtonRequest, SimulatorClipboardRequest,
    SimulatorInputSet, SimulatorSoftwareKeyboardRequest, ViewSelector,
};
use crate::event::{
    SimulatorClipboardCopyRequest, SimulatorClipboardCutRequest, SimulatorClipboardOperation,
    SimulatorClipboardPasteRequest, SimulatorClipboardSelectAllRequest,
    SimulatorInputHardwareButtonRequest, SimulatorInputKeyRequest,
    SimulatorInputModifiedKeyRequest, SimulatorInputTextRequest, SimulatorSoftwareKeyboard,
    SimulatorTouch, SimulatorTouchPhase,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
pub(super) use clipboard::SimulatorClipboard;
use clipboard::SimulatorClipboardInput;
use control::SimulatorControlPlugin;
pub(crate) use hid::{HidBroker, HidPrimitive, HidRequest};
use keyboard::AxeKeyboardStep;
pub(super) use keyboard::SimulatorKeyboard;
use shortcut::SimulatorNativeKeyPlugin;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

mod clipboard;
mod control;
mod hid;
mod keyboard;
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
        .add_message::<SimulatorInputRequest>()
        .add_message::<SimulatorClipboardInputRequest>()
        .add_plugins((SimulatorNativeKeyPlugin, SimulatorControlPlugin))
        .add_systems(
            PostUpdate,
            (
                handle_button_requests.run_if(on_message::<HardwareButtonRequest>),
                handle_clipboard_requests.run_if(on_message::<SimulatorClipboardRequest>),
            )
                .chain()
                .in_set(DirectInputSet),
        )
        .add_systems(
            PostUpdate,
            (
                send_clipboard_requests.run_if(on_message::<SimulatorClipboardInputRequest>),
                send_key_requests.run_if(on_message::<SimulatorInputRequest>),
            )
                .chain()
                .in_set(DispatchInputSet),
        )
        .add_plugins(UiIpcEventPlugin::<(
            SimulatorTouch,
            SimulatorSoftwareKeyboard,
            SimulatorInputTextRequest,
            SimulatorInputKeyRequest,
            SimulatorInputModifiedKeyRequest,
            SimulatorInputHardwareButtonRequest,
        )>::default())
        .add_plugins(UiIpcEventPlugin::<(
            SimulatorClipboardCopyRequest,
            SimulatorClipboardCutRequest,
            SimulatorClipboardPasteRequest,
            SimulatorClipboardSelectAllRequest,
        )>::default())
        .add_observer(touch)
        .add_observer(text)
        .add_observer(key)
        .add_observer(modified_key)
        .add_observer(hardware_button)
        .add_observer(clipboard_copy)
        .add_observer(clipboard_cut)
        .add_observer(clipboard_paste)
        .add_observer(clipboard_select_all)
        .add_observer(software_keyboard);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DirectInputSet;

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
struct SimulatorClipboardInputRequest {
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

fn touch(
    trigger: On<UiEvent<SimulatorTouch>>,
    mut attachments: Query<(&DevicePoints, &HidBroker, &mut DeviceTouchSession)>,
) {
    let Ok((points, hid, mut session)) = attachments.get_mut(trigger.event_target()) else {
        return;
    };
    let touch = &trigger.event().payload;
    let Some(point) = TouchPoint(touch).normalize((points.0, points.1)) else {
        return;
    };
    let mut requests = Vec::new();
    match touch.phase {
        SimulatorTouchPhase::Down => {
            if let Some(previous) = session.last {
                requests.push(HidRequest::up(previous));
            }
            session.start = Some(point);
            session.last = Some(point);
            session.dragging = false;
            requests.push(HidRequest::down(point));
        }
        SimulatorTouchPhase::Move => {
            let Some(start) = session.start else {
                return;
            };
            let distance = ((point.0 - start.0).powi(2) + (point.1 - start.1).powi(2)).sqrt();
            if !session.dragging && distance >= DeviceTouchSession::DRAG_THRESHOLD {
                session.dragging = true;
            }
            session.last = Some(point);
            if session.dragging {
                requests.push(HidRequest::move_to(point));
            }
        }
        SimulatorTouchPhase::Up => {
            if session.start.take().is_none() {
                return;
            }
            if !session.dragging {
                session.focus = Some(point);
            }
            session.last = None;
            requests.push(HidRequest::up(point));
            session.dragging = false;
        }
        SimulatorTouchPhase::Cancel => {
            session.start = None;
            if let Some(last) = session.last.take() {
                requests.push(HidRequest::up(last));
            }
            session.last = None;
            session.dragging = false;
        }
        SimulatorTouchPhase::Tap => {
            session.start = None;
            session.last = None;
            session.focus = Some(point);
            session.dragging = false;
            requests.push(HidRequest::tap(point));
        }
    }
    for request in requests {
        if hid.sender.send(request).is_err() {
            tracing::error!("simulator input worker stopped");
        }
    }
}

struct TouchPoint<'a>(&'a SimulatorTouch);

impl TouchPoint<'_> {
    fn normalize(&self, points: (f32, f32)) -> Option<(f32, f32)> {
        if points.0 <= 0.0 || points.1 <= 0.0 {
            return None;
        }
        let max_x = (points.0 - 1.0).max(0.0);
        let max_y = (points.1 - 1.0).max(0.0);
        Some((
            self.0.x.clamp(0.0, 1.0) * max_x,
            self.0.y.clamp(0.0, 1.0) * max_y,
        ))
    }
}

fn text(
    trigger: On<UiEvent<SimulatorInputTextRequest>>,
    mut requests: MessageWriter<SimulatorInputRequest>,
) {
    requests.write(SimulatorInputRequest {
        view: Some(trigger.event_target()),
        input: AxeKeyboardStep::text(trigger.event().payload.text.clone()),
    });
}

fn key(
    trigger: On<UiEvent<SimulatorInputKeyRequest>>,
    mut requests: MessageWriter<SimulatorInputRequest>,
) {
    requests.write(SimulatorInputRequest {
        view: Some(trigger.event_target()),
        input: AxeKeyboardStep::key(trigger.event().payload.code),
    });
}

fn modified_key(
    trigger: On<UiEvent<SimulatorInputModifiedKeyRequest>>,
    mut requests: MessageWriter<SimulatorInputRequest>,
) {
    requests.write(SimulatorInputRequest {
        view: Some(trigger.event_target()),
        input: AxeKeyboardStep::modified_key(
            trigger.event().payload.code,
            trigger.event().payload.modifiers,
        ),
    });
}

fn hardware_button(
    trigger: On<UiEvent<SimulatorInputHardwareButtonRequest>>,
    mut requests: MessageWriter<SimulatorInputRequest>,
) {
    requests.write(SimulatorInputRequest {
        view: Some(trigger.event_target()),
        input: AxeKeyboardStep::hardware_button(trigger.event().payload.button),
    });
}

fn clipboard_copy(
    trigger: On<UiEvent<SimulatorClipboardCopyRequest>>,
    mut requests: MessageWriter<SimulatorClipboardInputRequest>,
) {
    requests.write(SimulatorClipboardInputRequest {
        view: Some(trigger.event_target()),
        input: SimulatorClipboardInput::Copy,
    });
}

fn clipboard_cut(
    trigger: On<UiEvent<SimulatorClipboardCutRequest>>,
    mut requests: MessageWriter<SimulatorClipboardInputRequest>,
) {
    requests.write(SimulatorClipboardInputRequest {
        view: Some(trigger.event_target()),
        input: SimulatorClipboardInput::Cut,
    });
}

fn clipboard_paste(
    trigger: On<UiEvent<SimulatorClipboardPasteRequest>>,
    mut requests: MessageWriter<SimulatorClipboardInputRequest>,
) {
    requests.write(SimulatorClipboardInputRequest {
        view: Some(trigger.event_target()),
        input: SimulatorClipboardInput::Paste,
    });
}

fn clipboard_select_all(
    trigger: On<UiEvent<SimulatorClipboardSelectAllRequest>>,
    mut requests: MessageWriter<SimulatorClipboardInputRequest>,
) {
    requests.write(SimulatorClipboardInputRequest {
        view: Some(trigger.event_target()),
        input: SimulatorClipboardInput::SelectAll,
    });
}

fn software_keyboard(
    trigger: On<UiEvent<SimulatorSoftwareKeyboard>>,
    mut requests: MessageWriter<SimulatorSoftwareKeyboardRequest>,
) {
    requests.write(SimulatorSoftwareKeyboardRequest {
        view: Some(trigger.event_target()),
    });
}

fn handle_button_requests(
    mut requests: MessageReader<HardwareButtonRequest>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
) {
    for request in requests.read() {
        inputs.write(SimulatorInputRequest {
            view: request.view,
            input: AxeKeyboardStep::hardware_button(request.button),
        });
    }
}

fn handle_clipboard_requests(
    mut requests: MessageReader<SimulatorClipboardRequest>,
    mut inputs: MessageWriter<SimulatorClipboardInputRequest>,
) {
    for request in requests.read() {
        let input = match request.operation {
            SimulatorClipboardOperation::Copy => SimulatorClipboardInput::Copy,
            SimulatorClipboardOperation::Cut => SimulatorClipboardInput::Cut,
            SimulatorClipboardOperation::Paste => SimulatorClipboardInput::Paste,
            SimulatorClipboardOperation::SelectAll => SimulatorClipboardInput::SelectAll,
        };
        inputs.write(SimulatorClipboardInputRequest {
            view: request.view,
            input,
        });
    }
}

fn send_clipboard_requests(
    mut requests: MessageReader<SimulatorClipboardInputRequest>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: Query<(Entity, &SimulatorClipboard, &HidBroker, &DeviceTouchSession)>,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let target = request
            .view
            .filter(|entity| attachments.contains(*entity))
            .or_else(|| ViewSelector(active).select(attachments.iter().map(|(entity, ..)| entity)));
        let Some(target) = target else {
            continue;
        };
        let Ok((_, clipboard, hid, touch)) = attachments.get(target) else {
            continue;
        };
        if request.input == SimulatorClipboardInput::SelectAll
            && let Some(point) = touch.focus
        {
            if hid.sender.send(HidRequest::triple_tap(point)).is_err() {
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
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: Query<(Entity, &SimulatorKeyboard), Without<Attempt>>,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let target = request
            .view
            .filter(|entity| attachments.contains(*entity))
            .or_else(|| ViewSelector(active).select(attachments.iter().map(|(entity, _)| entity)));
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
        let touch = SimulatorTouch {
            phase: SimulatorTouchPhase::Move,
            x: 0.5,
            y: 0.5,
        };

        let point = TouchPoint(&touch).normalize(POINTS).expect("resolved");

        assert!((point.0 - 200.5).abs() < 0.01, "got {point:?}");
        assert!((point.1 - 436.5).abs() < 0.01, "got {point:?}");
    }

    #[test]
    fn fractions_outside_the_image_are_clamped_onto_it() {
        let touch = SimulatorTouch {
            phase: SimulatorTouchPhase::Down,
            x: -0.5,
            y: 2.0,
        };

        let point = TouchPoint(&touch).normalize(POINTS).expect("resolved");

        assert_eq!(point.0, 0.0);
        assert!((point.1 - (POINTS.1 - 1.0)).abs() < 0.01, "got {point:?}");
    }

    #[test]
    fn a_device_with_no_measured_point_size_has_no_gesture() {
        let touch = SimulatorTouch {
            phase: SimulatorTouchPhase::Down,
            x: 0.5,
            y: 0.5,
        };

        assert!(TouchPoint(&touch).normalize((0.0, 0.0)).is_none());
    }
}
