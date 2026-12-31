use super::super::attachment::Attempt;
use super::super::device::{Axe, SimulatorDevice};
use super::super::{
    DevicePixels, DevicePoints, SimulatorButton, SimulatorButtonPressRequest,
    SimulatorControlResponse, SimulatorKeyPressRequest, SimulatorSwipeRequest, SimulatorTapRequest,
    SimulatorTypeTextRequest, ViewSelector,
};
use super::hid::{HidBroker, HidRequest};
use super::keyboard::{AxeKeyboardStep, SimulatorKeyboard};
use super::{ControlInputSet, SimulatorInputRequest};
use crate::SimulatorPlugin;
use crate::event::HardwareButton;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::Selected;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ControlStage {
    Touch,
    Keyboard,
}

pub(super) struct SimulatorControlPlugin;

impl Plugin for SimulatorControlPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            PostUpdate,
            (ControlStage::Touch, ControlStage::Keyboard)
                .chain()
                .in_set(ControlInputSet),
        )
        .add_systems(
            PostUpdate,
            (
                apply_tap_requests.pipe(send_responses),
                apply_swipe_requests.pipe(send_responses),
            )
                .chain()
                .in_set(ControlStage::Touch),
        )
        .add_systems(
            PostUpdate,
            (
                apply_type_text_requests.pipe(send_responses),
                apply_key_press_requests.pipe(send_responses),
                apply_button_press_requests.pipe(send_responses),
            )
                .chain()
                .in_set(ControlStage::Keyboard),
        );
    }
}

pub struct DeviceCoordinates {
    points: (f32, f32),
    pixels: (u32, u32),
}

impl TryFrom<((f32, f32), (u32, u32))> for DeviceCoordinates {
    type Error = &'static str;

    fn try_from((points, pixels): ((f32, f32), (u32, u32))) -> Result<Self, Self::Error> {
        if points.0 <= 0.0 || points.1 <= 0.0 || pixels.0 == 0 || pixels.1 == 0 {
            return Err("simulator dimensions are invalid");
        }
        Ok(Self { points, pixels })
    }
}

impl TryFrom<(Option<&DevicePoints>, Option<&DevicePixels>)> for DeviceCoordinates {
    type Error = String;

    fn try_from(
        (points, pixels): (Option<&DevicePoints>, Option<&DevicePixels>),
    ) -> Result<Self, Self::Error> {
        let points = points.ok_or("simulator point dimensions are unavailable")?;
        let pixels = pixels.ok_or("simulator pixel dimensions are unavailable")?;
        Self::try_from(((points.0, points.1), (pixels.0, pixels.1))).map_err(str::to_string)
    }
}

impl From<(&DeviceCoordinates, (u32, u32))> for DevicePoints {
    fn from((coords, pixel): (&DeviceCoordinates, (u32, u32))) -> Self {
        let max_pixel_x = coords.pixels.0.saturating_sub(1).max(1) as f32;
        let max_pixel_y = coords.pixels.1.saturating_sub(1).max(1) as f32;
        let max_point_x = (coords.points.0 - 1.0).max(0.0);
        let max_point_y = (coords.points.1 - 1.0).max(0.0);
        Self(
            pixel.0.min(coords.pixels.0.saturating_sub(1)) as f32 / max_pixel_x * max_point_x,
            pixel.1.min(coords.pixels.1.saturating_sub(1)) as f32 / max_pixel_y * max_point_y,
        )
    }
}

fn apply_tap_requests(
    mut requests: PopulatedMessageReader<SimulatorTapRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<
        (
            Entity,
            Option<&DevicePoints>,
            Option<&DevicePixels>,
            Option<&HidBroker>,
        ),
        (With<SimulatorDevice>, With<Axe>, Without<Attempt>),
    >,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let target = ViewSelector::from((
            ViewSelector(active),
            attachments.iter().map(|(entity, ..)| entity),
        ))
        .0;
        let Some(target) = target else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let Ok((_, points, pixels, hid)) = attachments.get(target) else {
            continue;
        };
        let result = match (DeviceCoordinates::try_from((points, pixels)), hid) {
            (Ok(coordinates), Some(hid)) => {
                let point = DevicePoints::from((&coordinates, (request.x, request.y)));
                if hid
                    .sender
                    .send(HidRequest::from((point.0, point.1)))
                    .is_err()
                {
                    tracing::error!("simulator input worker stopped");
                }
                Ok(format!(
                    "tapped simulator at ({}, {})",
                    request.x, request.y
                ))
            }
            (Err(error), _) => Err(error),
            (_, None) => Err("simulator input is unavailable".to_string()),
        };
        responses.push(SimulatorControlResponse {
            request_id: request.request_id,
            result,
        });
    }
    responses
}

fn apply_swipe_requests(
    mut requests: PopulatedMessageReader<SimulatorSwipeRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<
        (
            Entity,
            Option<&DevicePoints>,
            Option<&DevicePixels>,
            Option<&HidBroker>,
        ),
        (With<SimulatorDevice>, With<Axe>, Without<Attempt>),
    >,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let target = ViewSelector::from((
            ViewSelector(active),
            attachments.iter().map(|(entity, ..)| entity),
        ))
        .0;
        let Some(target) = target else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let Ok((_, points, pixels, hid)) = attachments.get(target) else {
            continue;
        };
        let result = match (DeviceCoordinates::try_from((points, pixels)), hid) {
            (Ok(coordinates), Some(hid)) => {
                let from = DevicePoints::from((&coordinates, (request.start_x, request.start_y)));
                let to = DevicePoints::from((&coordinates, (request.end_x, request.end_y)));
                if hid
                    .sender
                    .send(HidRequest::from((
                        (from.0, from.1),
                        (to.0, to.1),
                        request.duration_ms,
                    )))
                    .is_err()
                {
                    tracing::error!("simulator input worker stopped");
                }
                Ok(format!(
                    "swiped simulator from ({}, {}) to ({}, {})",
                    request.start_x, request.start_y, request.end_x, request.end_y
                ))
            }
            (Err(error), _) => Err(error),
            (_, None) => Err("simulator input is unavailable".to_string()),
        };
        responses.push(SimulatorControlResponse {
            request_id: request.request_id,
            result,
        });
    }
    responses
}

fn apply_type_text_requests(
    mut requests: PopulatedMessageReader<SimulatorTypeTextRequest>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<
        (Entity, Has<SimulatorKeyboard>),
        (With<SimulatorDevice>, With<Axe>, Without<Attempt>),
    >,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let target = ViewSelector::from((
            ViewSelector(active),
            attachments.iter().map(|(entity, ..)| entity),
        ))
        .0;
        let Some(target) = target else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let Ok((_, has_keyboard)) = attachments.get(target) else {
            continue;
        };
        if !has_keyboard {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("simulator keyboard is unavailable".to_string()),
            });
            continue;
        }
        inputs.write(SimulatorInputRequest {
            view: Some(target),
            input: AxeKeyboardStep::from(request.text.clone()),
        });
        responses.push(SimulatorControlResponse {
            request_id: request.request_id,
            result: Ok("typed text into simulator".to_string()),
        });
    }
    responses
}

fn apply_key_press_requests(
    mut requests: PopulatedMessageReader<SimulatorKeyPressRequest>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<
        (Entity, Has<SimulatorKeyboard>),
        (With<SimulatorDevice>, With<Axe>, Without<Attempt>),
    >,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let target = ViewSelector::from((
            ViewSelector(active),
            attachments.iter().map(|(entity, ..)| entity),
        ))
        .0;
        let Some(target) = target else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let Ok((_, has_keyboard)) = attachments.get(target) else {
            continue;
        };
        if !has_keyboard {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("simulator keyboard is unavailable".to_string()),
            });
            continue;
        }
        inputs.write(SimulatorInputRequest {
            view: Some(target),
            input: AxeKeyboardStep::from(u16::from(request.keycode)),
        });
        responses.push(SimulatorControlResponse {
            request_id: request.request_id,
            result: Ok(format!("pressed simulator keycode {}", request.keycode)),
        });
    }
    responses
}

fn apply_button_press_requests(
    mut requests: PopulatedMessageReader<SimulatorButtonPressRequest>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<
        (Entity, Has<SimulatorKeyboard>),
        (With<SimulatorDevice>, With<Axe>, Without<Attempt>),
    >,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let target = ViewSelector::from((
            ViewSelector(active),
            attachments.iter().map(|(entity, ..)| entity),
        ))
        .0;
        let Some(target) = target else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let Ok((_, has_keyboard)) = attachments.get(target) else {
            continue;
        };
        if !has_keyboard {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("simulator keyboard is unavailable".to_string()),
            });
            continue;
        }
        let button = match request.button {
            SimulatorButton::Home => HardwareButton::Home,
            SimulatorButton::Lock => HardwareButton::Lock,
            SimulatorButton::Siri => HardwareButton::Siri,
        };
        inputs.write(SimulatorInputRequest {
            view: Some(target),
            input: AxeKeyboardStep::from(button),
        });
        responses.push(SimulatorControlResponse {
            request_id: request.request_id,
            result: Ok("pressed simulator hardware button".to_string()),
        });
    }
    responses
}

fn send_responses(
    In(outcomes): In<Vec<SimulatorControlResponse>>,
    mut responses: MessageWriter<SimulatorControlResponse>,
) {
    for response in outcomes {
        responses.write(response);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn screenshot_pixels_map_to_simulator_points() {
        let coordinates =
            DeviceCoordinates::try_from(((402.0, 874.0), (1206, 2622))).expect("mapping");

        let point = DevicePoints::from((&coordinates, (603, 1311)));

        assert!((point.0 - 200.67).abs() < 0.01);
        assert!((point.1 - 436.67).abs() < 0.01);
    }

    #[test]
    fn booting_attempt_entities_are_ignored_by_control_requests() {
        let mut app = App::new();
        app.add_message::<SimulatorTapRequest>()
            .add_message::<SimulatorSwipeRequest>()
            .add_message::<SimulatorTypeTextRequest>()
            .add_message::<SimulatorKeyPressRequest>()
            .add_message::<SimulatorButtonPressRequest>()
            .add_message::<SimulatorControlResponse>()
            .add_message::<SimulatorInputRequest>()
            .add_plugins(SimulatorControlPlugin);

        app.world_mut().spawn((
            Attempt,
            SimulatorDevice {
                udid: "BOOTING".into(),
                name: "Phone".into(),
                version: None,
            },
            Axe {
                path: PathBuf::from("/usr/bin/true"),
            },
        ));

        app.world_mut().write_message(SimulatorTypeTextRequest {
            request_id: [1; 16],
            text: "hello".into(),
        });
        app.world_mut().write_message(SimulatorKeyPressRequest {
            request_id: [2; 16],
            keycode: 4,
        });
        app.world_mut().write_message(SimulatorButtonPressRequest {
            request_id: [3; 16],
            button: SimulatorButton::Home,
        });
        app.update();

        let responses: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<SimulatorControlResponse>>()
            .drain()
            .collect();
        assert_eq!(responses.len(), 3);
        for response in responses {
            assert_eq!(
                response.result.as_ref().map_err(String::as_str),
                Err("no iOS Simulator is attached")
            );
        }
        assert!(
            app.world()
                .resource::<Messages<SimulatorInputRequest>>()
                .is_empty()
        );
    }
}
