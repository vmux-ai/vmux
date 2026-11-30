use super::super::device::{Axe, SimulatorDevice};
use super::super::{
    ActiveSimulatorView, DevicePixels, DevicePoints, SimulatorButton, SimulatorButtonPressRequest,
    SimulatorControlResponse, SimulatorKeyPressRequest, SimulatorSwipeRequest, SimulatorTapRequest,
    SimulatorTypeTextRequest,
};
use super::keyboard::AxeKeyboardStep;
use super::{ControlInputSet, SimulatorInputRequest};
use crate::driver::hid::{HidBroker, HidRequest};
use crate::event::HardwareButton;
use bevy::prelude::*;

pub(super) struct SimulatorControlPlugin;

impl Plugin for SimulatorControlPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                handle_tap_requests,
                handle_swipe_requests,
                handle_type_text_requests,
                handle_key_press_requests,
                handle_button_press_requests,
            )
                .chain()
                .in_set(ControlInputSet),
        );
    }
}

pub struct DeviceCoordinates {
    points: (f32, f32),
    pixels: (u32, u32),
}

type ControlAttachments<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static SimulatorDevice,
        &'static Axe,
        Option<&'static DevicePoints>,
        Option<&'static DevicePixels>,
        Option<&'static HidBroker>,
    ),
>;

impl DeviceCoordinates {
    pub fn new(points: (f32, f32), pixels: (u32, u32)) -> Option<Self> {
        if points.0 <= 0.0 || points.1 <= 0.0 || pixels.0 == 0 || pixels.1 == 0 {
            return None;
        }
        Some(Self { points, pixels })
    }

    fn from_components(
        points: Option<&DevicePoints>,
        pixels: Option<&DevicePixels>,
    ) -> Result<Self, String> {
        let points = points.ok_or("simulator point dimensions are unavailable")?;
        let pixels = pixels.ok_or("simulator pixel dimensions are unavailable")?;
        Self::new((points.0, points.1), (pixels.0, pixels.1))
            .ok_or_else(|| "simulator dimensions are invalid".to_string())
    }

    pub fn point(&self, pixel: (u32, u32)) -> (f32, f32) {
        let max_pixel_x = self.pixels.0.saturating_sub(1).max(1) as f32;
        let max_pixel_y = self.pixels.1.saturating_sub(1).max(1) as f32;
        let max_point_x = (self.points.0 - 1.0).max(0.0);
        let max_point_y = (self.points.1 - 1.0).max(0.0);
        (
            pixel.0.min(self.pixels.0.saturating_sub(1)) as f32 / max_pixel_x * max_point_x,
            pixel.1.min(self.pixels.1.saturating_sub(1)) as f32 / max_pixel_y * max_point_y,
        )
    }
}

fn handle_tap_requests(
    mut requests: MessageReader<SimulatorTapRequest>,
    mut responses: MessageWriter<SimulatorControlResponse>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: ControlAttachments,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let target =
            ActiveSimulatorView::select(active, attachments.iter().map(|(entity, ..)| entity));
        let Some(target) = target else {
            responses.write(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let Ok((_, _, _, points, pixels, hid)) = attachments.get(target) else {
            continue;
        };
        let result = match (DeviceCoordinates::from_components(points, pixels), hid) {
            (Ok(coordinates), Some(hid)) => {
                hid.dispatch(HidRequest::tap(coordinates.point((request.x, request.y))));
                Ok(format!(
                    "tapped simulator at ({}, {})",
                    request.x, request.y
                ))
            }
            (Err(error), _) => Err(error),
            (_, None) => Err("simulator input is unavailable".to_string()),
        };
        responses.write(SimulatorControlResponse {
            request_id: request.request_id,
            result,
        });
    }
}

fn handle_swipe_requests(
    mut requests: MessageReader<SimulatorSwipeRequest>,
    mut responses: MessageWriter<SimulatorControlResponse>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: ControlAttachments,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let target =
            ActiveSimulatorView::select(active, attachments.iter().map(|(entity, ..)| entity));
        let Some(target) = target else {
            responses.write(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let Ok((_, _, _, points, pixels, hid)) = attachments.get(target) else {
            continue;
        };
        let result = match (DeviceCoordinates::from_components(points, pixels), hid) {
            (Ok(coordinates), Some(hid)) => {
                let from = coordinates.point((request.start_x, request.start_y));
                let to = coordinates.point((request.end_x, request.end_y));
                hid.dispatch(HidRequest::swipe(from, to, request.duration_ms));
                Ok(format!(
                    "swiped simulator from ({}, {}) to ({}, {})",
                    request.start_x, request.start_y, request.end_x, request.end_y
                ))
            }
            (Err(error), _) => Err(error),
            (_, None) => Err("simulator input is unavailable".to_string()),
        };
        responses.write(SimulatorControlResponse {
            request_id: request.request_id,
            result,
        });
    }
}

fn handle_type_text_requests(
    mut requests: MessageReader<SimulatorTypeTextRequest>,
    mut responses: MessageWriter<SimulatorControlResponse>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: ControlAttachments,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let target =
            ActiveSimulatorView::select(active, attachments.iter().map(|(entity, ..)| entity));
        let Some(target) = target else {
            responses.write(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        inputs.write(SimulatorInputRequest {
            view: Some(target),
            input: AxeKeyboardStep::text(request.text.clone()),
        });
        responses.write(SimulatorControlResponse {
            request_id: request.request_id,
            result: Ok("typed text into simulator".to_string()),
        });
    }
}

fn handle_key_press_requests(
    mut requests: MessageReader<SimulatorKeyPressRequest>,
    mut responses: MessageWriter<SimulatorControlResponse>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: ControlAttachments,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let target =
            ActiveSimulatorView::select(active, attachments.iter().map(|(entity, ..)| entity));
        let Some(target) = target else {
            responses.write(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        inputs.write(SimulatorInputRequest {
            view: Some(target),
            input: AxeKeyboardStep::key(u16::from(request.keycode)),
        });
        responses.write(SimulatorControlResponse {
            request_id: request.request_id,
            result: Ok(format!("pressed simulator keycode {}", request.keycode)),
        });
    }
}

fn handle_button_press_requests(
    mut requests: MessageReader<SimulatorButtonPressRequest>,
    mut responses: MessageWriter<SimulatorControlResponse>,
    mut inputs: MessageWriter<SimulatorInputRequest>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: ControlAttachments,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let target =
            ActiveSimulatorView::select(active, attachments.iter().map(|(entity, ..)| entity));
        let Some(target) = target else {
            responses.write(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let button = match request.button {
            SimulatorButton::Home => HardwareButton::Home,
            SimulatorButton::Lock => HardwareButton::Lock,
            SimulatorButton::Siri => HardwareButton::Siri,
        };
        inputs.write(SimulatorInputRequest {
            view: Some(target),
            input: AxeKeyboardStep::hardware_button(button),
        });
        responses.write(SimulatorControlResponse {
            request_id: request.request_id,
            result: Ok("pressed simulator hardware button".to_string()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_pixels_map_to_simulator_points() {
        let coordinates = DeviceCoordinates::new((402.0, 874.0), (1206, 2622)).expect("mapping");

        let point = coordinates.point((603, 1311));

        assert!((point.0 - 200.67).abs() < 0.01);
        assert!((point.1 - 436.67).abs() < 0.01);
    }
}
