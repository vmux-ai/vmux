use super::media::{
    SimulatorConsoleLogsToolRequest, SimulatorRecordVideoRequest, SimulatorUiConfigToolRequest,
    SimulatorVisualDiffToolRequest,
};
use super::{
    AgentSimulatorButtonPress, AgentSimulatorConsoleLogs, AgentSimulatorKeyPress,
    AgentSimulatorRecordVideo, AgentSimulatorScreenshot, AgentSimulatorSwipe, AgentSimulatorTap,
    AgentSimulatorTypeText, AgentSimulatorUiConfig, AgentSimulatorVisualDiff,
    SimulatorButtonPressRequest, SimulatorControlResponse, SimulatorKeyPressRequest,
    SimulatorQueryRouteSet, SimulatorResponseForwardSet, SimulatorScreenshotRequest,
    SimulatorScreenshotResponse, SimulatorSwipeRequest, SimulatorTapRequest,
    SimulatorTypeTextRequest,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentImage, AgentQueryResult, AgentRequestId, ClientMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_tool::ToolQueryMessage;

pub(super) struct SimulatorQueryBridgePlugin;

impl Plugin for SimulatorQueryBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                route_screenshot_queries
                    .run_if(on_message::<ToolQueryMessage<AgentSimulatorScreenshot>>),
                route_tap_queries.run_if(on_message::<ToolQueryMessage<AgentSimulatorTap>>),
                route_swipe_queries.run_if(on_message::<ToolQueryMessage<AgentSimulatorSwipe>>),
                route_text_queries.run_if(on_message::<ToolQueryMessage<AgentSimulatorTypeText>>),
                route_key_queries.run_if(on_message::<ToolQueryMessage<AgentSimulatorKeyPress>>),
                route_button_queries
                    .run_if(on_message::<ToolQueryMessage<AgentSimulatorButtonPress>>),
                route_record_queries
                    .run_if(on_message::<ToolQueryMessage<AgentSimulatorRecordVideo>>),
                route_visual_diff_queries
                    .run_if(on_message::<ToolQueryMessage<AgentSimulatorVisualDiff>>),
                route_console_logs_queries
                    .run_if(on_message::<ToolQueryMessage<AgentSimulatorConsoleLogs>>),
                route_ui_config_queries
                    .run_if(on_message::<ToolQueryMessage<AgentSimulatorUiConfig>>),
            )
                .in_set(SimulatorQueryRouteSet),
        )
        .add_systems(
            PostUpdate,
            (
                forward_control_responses
                    .pipe(send_query_results)
                    .run_if(on_message::<SimulatorControlResponse>),
                forward_screenshot_responses
                    .pipe(send_query_results)
                    .run_if(on_message::<SimulatorScreenshotResponse>),
            )
                .in_set(SimulatorResponseForwardSet),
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

fn route_record_queries(
    mut queries: MessageReader<ToolQueryMessage<AgentSimulatorRecordVideo>>,
    mut records: MessageWriter<SimulatorRecordVideoRequest>,
) {
    for request in queries.read() {
        records.write(SimulatorRecordVideoRequest {
            request_id: request.request_id.0,
            start: request.payload.start,
            output: request.payload.output.clone(),
        });
    }
}

fn route_visual_diff_queries(
    mut queries: MessageReader<ToolQueryMessage<AgentSimulatorVisualDiff>>,
    mut diffs: MessageWriter<SimulatorVisualDiffToolRequest>,
) {
    for request in queries.read() {
        diffs.write(SimulatorVisualDiffToolRequest {
            request_id: request.request_id.0,
            baseline: request.payload.baseline.clone(),
            current: request.payload.current.clone(),
            diff_output: request.payload.diff_output.clone(),
        });
    }
}

fn route_console_logs_queries(
    mut queries: MessageReader<ToolQueryMessage<AgentSimulatorConsoleLogs>>,
    mut logs: MessageWriter<SimulatorConsoleLogsToolRequest>,
) {
    for request in queries.read() {
        logs.write(SimulatorConsoleLogsToolRequest {
            request_id: request.request_id.0,
            seconds: request.payload.seconds,
            filter: request.payload.filter.clone(),
            limit: request.payload.limit as usize,
        });
    }
}

fn route_ui_config_queries(
    mut queries: MessageReader<ToolQueryMessage<AgentSimulatorUiConfig>>,
    mut configs: MessageWriter<SimulatorUiConfigToolRequest>,
) {
    for request in queries.read() {
        configs.write(SimulatorUiConfigToolRequest {
            request_id: request.request_id.0,
            appearance: request.payload.appearance.clone(),
            content_size: request.payload.content_size.clone(),
        });
    }
}

fn forward_control_responses(
    mut responses: MessageReader<SimulatorControlResponse>,
) -> Vec<AgentQueryResult> {
    let mut results = Vec::new();
    for response in responses.read() {
        let (content, is_error) = match &response.result {
            Ok(content) => (content.clone(), false),
            Err(message) => (message.clone(), true),
        };
        results.push(AgentQueryResult {
            request_id: AgentRequestId(response.request_id),
            content,
            is_error,
            image: None,
        });
    }
    results
}

fn forward_screenshot_responses(
    mut responses: MessageReader<SimulatorScreenshotResponse>,
) -> Vec<AgentQueryResult> {
    let mut results = Vec::new();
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
        results.push(AgentQueryResult {
            request_id: AgentRequestId(response.request_id),
            content,
            is_error,
            image,
        });
    }
    results
}

fn send_query_results(
    In(results): In<Vec<AgentQueryResult>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for result in results {
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(result)));
    }
}
