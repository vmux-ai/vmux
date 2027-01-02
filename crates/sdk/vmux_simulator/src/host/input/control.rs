use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::Selected;

use super::super::attachment::Attempt;
use super::super::device::{Axe, Device};
use super::super::{
    ButtonPressRequest, ControlResponse, DevicePixels, DevicePoints, KeyPressRequest,
    SimulatorPlugin, SwipeRequest, TapRequest, TypeTextRequest, ViewSelector,
};
use super::hid::{HidBroker, HidRequest};
use super::keyboard::{AxeKeyboardStep, SimulatorKeyboard};
use super::{ControlInputSet, SimulatorInputRequest};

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

struct DeviceCoordinates {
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
    mut requests: PopulatedMessageReader<TapRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<
        (
            Entity,
            Option<&DevicePoints>,
            Option<&DevicePixels>,
            Option<&HidBroker>,
        ),
        (With<Device>, With<Axe>, Without<Attempt>),
    >,
) -> Vec<ControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let target = ViewSelector::from((
            ViewSelector(active),
            attachments.iter().map(|(entity, ..)| entity),
        ))
        .0;
        let Some(target) = target else {
            responses.push(ControlResponse {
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
        responses.push(ControlResponse {
            request_id: request.request_id,
            result,
        });
    }
    responses
}

fn apply_swipe_requests(
    mut requests: PopulatedMessageReader<SwipeRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<
        (
            Entity,
            Option<&DevicePoints>,
            Option<&DevicePixels>,
            Option<&HidBroker>,
        ),
        (With<Device>, With<Axe>, Without<Attempt>),
    >,
) -> Vec<ControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let target = ViewSelector::from((
            ViewSelector(active),
            attachments.iter().map(|(entity, ..)| entity),
        ))
        .0;
        let Some(target) = target else {
            responses.push(ControlResponse {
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
        responses.push(ControlResponse {
            request_id: request.request_id,
            result,
        });
    }
    responses
}

fn apply_type_text_requests(
    mut requests: PopulatedMessageReader<TypeTextRequest>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<
        (Entity, Has<SimulatorKeyboard>),
        (With<Device>, With<Axe>, Without<Attempt>),
    >,
) -> Vec<ControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let target = ViewSelector::from((
            ViewSelector(active),
            attachments.iter().map(|(entity, ..)| entity),
        ))
        .0;
        let Some(target) = target else {
            responses.push(ControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let Ok((_, has_keyboard)) = attachments.get(target) else {
            continue;
        };
        if !has_keyboard {
            responses.push(ControlResponse {
                request_id: request.request_id,
                result: Err("simulator keyboard is unavailable".to_string()),
            });
            continue;
        }
        inputs.write(SimulatorInputRequest {
            view: Some(target),
            input: AxeKeyboardStep::from(request.text.clone()),
        });
        responses.push(ControlResponse {
            request_id: request.request_id,
            result: Ok("typed text into simulator".to_string()),
        });
    }
    responses
}

fn apply_key_press_requests(
    mut requests: PopulatedMessageReader<KeyPressRequest>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<
        (Entity, Has<SimulatorKeyboard>),
        (With<Device>, With<Axe>, Without<Attempt>),
    >,
) -> Vec<ControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let target = ViewSelector::from((
            ViewSelector(active),
            attachments.iter().map(|(entity, ..)| entity),
        ))
        .0;
        let Some(target) = target else {
            responses.push(ControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let Ok((_, has_keyboard)) = attachments.get(target) else {
            continue;
        };
        if !has_keyboard {
            responses.push(ControlResponse {
                request_id: request.request_id,
                result: Err("simulator keyboard is unavailable".to_string()),
            });
            continue;
        }
        inputs.write(SimulatorInputRequest {
            view: Some(target),
            input: AxeKeyboardStep::from(u16::from(request.keycode)),
        });
        responses.push(ControlResponse {
            request_id: request.request_id,
            result: Ok(format!("pressed simulator keycode {}", request.keycode)),
        });
    }
    responses
}

fn apply_button_press_requests(
    mut requests: PopulatedMessageReader<ButtonPressRequest>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<
        (Entity, Has<SimulatorKeyboard>),
        (With<Device>, With<Axe>, Without<Attempt>),
    >,
) -> Vec<ControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let target = ViewSelector::from((
            ViewSelector(active),
            attachments.iter().map(|(entity, ..)| entity),
        ))
        .0;
        let Some(target) = target else {
            responses.push(ControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let Ok((_, has_keyboard)) = attachments.get(target) else {
            continue;
        };
        if !has_keyboard {
            responses.push(ControlResponse {
                request_id: request.request_id,
                result: Err("simulator keyboard is unavailable".to_string()),
            });
            continue;
        }
        inputs.write(SimulatorInputRequest {
            view: Some(target),
            input: AxeKeyboardStep::from(request.button),
        });
        responses.push(ControlResponse {
            request_id: request.request_id,
            result: Ok("pressed simulator hardware button".to_string()),
        });
    }
    responses
}

fn send_responses(
    In(outcomes): In<Vec<ControlResponse>>,
    mut responses: MessageWriter<ControlResponse>,
) {
    for response in outcomes {
        responses.write(response);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::HardwareButton;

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
        app.add_message::<TapRequest>()
            .add_message::<SwipeRequest>()
            .add_message::<TypeTextRequest>()
            .add_message::<KeyPressRequest>()
            .add_message::<ButtonPressRequest>()
            .add_message::<ControlResponse>()
            .add_message::<SimulatorInputRequest>()
            .add_plugins(SimulatorControlPlugin);

        app.world_mut().spawn((
            Attempt,
            Device {
                udid: "BOOTING".into(),
                name: "Phone".into(),
                version: None,
            },
            Axe {
                path: PathBuf::from("/usr/bin/true"),
            },
        ));

        app.world_mut().write_message(TypeTextRequest {
            request_id: [1; 16],
            text: "hello".into(),
        });
        app.world_mut().write_message(KeyPressRequest {
            request_id: [2; 16],
            keycode: 4,
        });
        app.world_mut().write_message(ButtonPressRequest {
            request_id: [3; 16],
            button: HardwareButton::Home,
        });
        app.update();

        let responses: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ControlResponse>>()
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
