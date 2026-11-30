use super::{
    AgentSimulatorButtonPress, AgentSimulatorKeyPress, AgentSimulatorScreenshot,
    AgentSimulatorSwipe, AgentSimulatorTap, AgentSimulatorTypeText, SimulatorButtonPressRequest,
    SimulatorControlResponse, SimulatorKeyPressRequest, SimulatorScreenshotRequest,
    SimulatorScreenshotResponse, SimulatorSwipeRequest, SimulatorTapRequest,
    SimulatorTypeTextRequest,
};
use bevy::prelude::*;
use vmux_api::protocol::{AgentImage, AgentQueryResult, AgentRequestId, ClientMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_tool::{ToolQueryMessage, ToolQueryRouteSet};

pub(super) struct SimulatorQueryBridgePlugin;

impl Plugin for SimulatorQueryBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                route_screenshot_queries,
                route_tap_queries,
                route_swipe_queries,
                route_text_queries,
                route_key_queries,
                route_button_queries,
            )
                .after(ToolQueryRouteSet),
        )
        .add_systems(
            Update,
            (forward_control_responses, forward_screenshot_responses),
        );
    }
}

fn route_screenshot_queries(
    mut queries: MessageReader<ToolQueryMessage<AgentSimulatorScreenshot>>,
    mut screenshots: MessageWriter<SimulatorScreenshotRequest>,
) {
    for request in queries.read() {
        screenshots.write(SimulatorScreenshotRequest {
            request_id: request.request_id.0,
        });
    }
}

fn route_tap_queries(
    mut queries: MessageReader<ToolQueryMessage<AgentSimulatorTap>>,
    mut taps: MessageWriter<SimulatorTapRequest>,
) {
    for request in queries.read() {
        taps.write(SimulatorTapRequest {
            request_id: request.request_id.0,
            x: request.payload.x,
            y: request.payload.y,
        });
    }
}

fn route_swipe_queries(
    mut queries: MessageReader<ToolQueryMessage<AgentSimulatorSwipe>>,
    mut swipes: MessageWriter<SimulatorSwipeRequest>,
) {
    for request in queries.read() {
        swipes.write(SimulatorSwipeRequest {
            request_id: request.request_id.0,
            start_x: request.payload.start_x,
            start_y: request.payload.start_y,
            end_x: request.payload.end_x,
            end_y: request.payload.end_y,
            duration_ms: request.payload.duration_ms,
        });
    }
}

fn route_text_queries(
    mut queries: MessageReader<ToolQueryMessage<AgentSimulatorTypeText>>,
    mut text: MessageWriter<SimulatorTypeTextRequest>,
) {
    for request in queries.read() {
        text.write(SimulatorTypeTextRequest {
            request_id: request.request_id.0,
            text: request.payload.text.clone(),
        });
    }
}

fn route_key_queries(
    mut queries: MessageReader<ToolQueryMessage<AgentSimulatorKeyPress>>,
    mut keys: MessageWriter<SimulatorKeyPressRequest>,
) {
    for request in queries.read() {
        keys.write(SimulatorKeyPressRequest {
            request_id: request.request_id.0,
            keycode: request.payload.keycode,
        });
    }
}

fn route_button_queries(
    mut queries: MessageReader<ToolQueryMessage<AgentSimulatorButtonPress>>,
    mut buttons: MessageWriter<SimulatorButtonPressRequest>,
) {
    for request in queries.read() {
        buttons.write(SimulatorButtonPressRequest {
            request_id: request.request_id.0,
            button: request.payload.button,
        });
    }
}

fn forward_control_responses(
    mut responses: MessageReader<SimulatorControlResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let (content, is_error) = match &response.result {
            Ok(content) => (content.clone(), false),
            Err(message) => (message.clone(), true),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult {
                request_id: AgentRequestId(response.request_id),
                content,
                is_error,
                image: None,
            },
        )));
    }
}

fn forward_screenshot_responses(
    mut responses: MessageReader<SimulatorScreenshotResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let (content, is_error, image) = match &response.result {
            Ok(image) => (
                format!("saved {} ({}×{})", image.path, image.width, image.height),
                false,
                Some(AgentImage {
                    path: image.path.clone(),
                    png: image.png.clone(),
                    width: image.width,
                    height: image.height,
                }),
            ),
            Err(message) => (message.clone(), true, None),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult {
                request_id: AgentRequestId(response.request_id),
                content,
                is_error,
                image,
            },
        )));
    }
}
