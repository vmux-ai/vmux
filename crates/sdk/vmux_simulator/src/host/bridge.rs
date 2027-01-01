use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentImage, AgentQueryResult, AgentRequestId, ClientMessage};
use vmux_tool::{QueryMessage, ToolQueryPlugin};
use vmux_transport::ServiceRequest;

use super::media::{
    ConsoleLogsToolRequest, RecordVideoRequest, UiConfigToolRequest, VisualDiffToolRequest,
};
use super::tool::{
    AgentSimulatorButtonPress, AgentSimulatorConsoleLogs, AgentSimulatorKeyPress,
    AgentSimulatorRecordVideo, AgentSimulatorScreenshot, AgentSimulatorSwipe, AgentSimulatorTap,
    AgentSimulatorTypeText, AgentSimulatorUiConfig, AgentSimulatorVisualDiff,
};
use super::{
    ButtonPressRequest, ControlResponse, KeyPressRequest, ScreenshotRequest, ScreenshotResponse,
    SimulatorQueryRouteSet, SimulatorResponseForwardSet, SwipeRequest, TapRequest, TypeTextRequest,
};

pub(super) struct SimulatorQueryBridgePlugin;

impl Plugin for SimulatorQueryBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ServiceRequest>()
            .add_plugins((
                ToolQueryPlugin::<AgentSimulatorScreenshot>::default(),
                ToolQueryPlugin::<AgentSimulatorTap>::default(),
                ToolQueryPlugin::<AgentSimulatorSwipe>::default(),
                ToolQueryPlugin::<AgentSimulatorTypeText>::default(),
                ToolQueryPlugin::<AgentSimulatorKeyPress>::default(),
                ToolQueryPlugin::<AgentSimulatorButtonPress>::default(),
                ToolQueryPlugin::<AgentSimulatorRecordVideo>::default(),
                ToolQueryPlugin::<AgentSimulatorVisualDiff>::default(),
                ToolQueryPlugin::<AgentSimulatorConsoleLogs>::default(),
                ToolQueryPlugin::<AgentSimulatorUiConfig>::default(),
            ))
            .add_systems(
                PostUpdate,
                (
                    route_screenshot_queries,
                    route_tap_queries,
                    route_swipe_queries,
                    route_text_queries,
                    route_key_queries,
                    route_button_queries,
                    route_record_queries,
                    route_visual_diff_queries,
                    route_console_logs_queries,
                    route_ui_config_queries,
                )
                    .in_set(SimulatorQueryRouteSet),
            )
            .add_systems(
                PostUpdate,
                (
                    forward_control_responses.pipe(send_query_results),
                    forward_screenshot_responses.pipe(send_query_results),
                )
                    .in_set(SimulatorResponseForwardSet),
            );
    }
}

fn route_screenshot_queries(
    mut queries: PopulatedMessageReader<QueryMessage<AgentSimulatorScreenshot>>,
    mut screenshots: MessageWriter<ScreenshotRequest>,
) {
    for request in queries.read() {
        screenshots.write(ScreenshotRequest {
            request_id: request.request_id.0,
        });
    }
}

fn route_tap_queries(
    mut queries: PopulatedMessageReader<QueryMessage<AgentSimulatorTap>>,
    mut taps: MessageWriter<TapRequest>,
) {
    for request in queries.read() {
        taps.write(TapRequest {
            request_id: request.request_id.0,
            x: request.payload.x,
            y: request.payload.y,
        });
    }
}

fn route_swipe_queries(
    mut queries: PopulatedMessageReader<QueryMessage<AgentSimulatorSwipe>>,
    mut swipes: MessageWriter<SwipeRequest>,
) {
    for request in queries.read() {
        swipes.write(SwipeRequest {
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
    mut queries: PopulatedMessageReader<QueryMessage<AgentSimulatorTypeText>>,
    mut text: MessageWriter<TypeTextRequest>,
) {
    for request in queries.read() {
        text.write(TypeTextRequest {
            request_id: request.request_id.0,
            text: request.payload.text.clone(),
        });
    }
}

fn route_key_queries(
    mut queries: PopulatedMessageReader<QueryMessage<AgentSimulatorKeyPress>>,
    mut keys: MessageWriter<KeyPressRequest>,
) {
    for request in queries.read() {
        keys.write(KeyPressRequest {
            request_id: request.request_id.0,
            keycode: request.payload.keycode,
        });
    }
}

fn route_button_queries(
    mut queries: PopulatedMessageReader<QueryMessage<AgentSimulatorButtonPress>>,
    mut buttons: MessageWriter<ButtonPressRequest>,
) {
    for request in queries.read() {
        buttons.write(ButtonPressRequest {
            request_id: request.request_id.0,
            button: request.payload.button,
        });
    }
}

fn route_record_queries(
    mut queries: PopulatedMessageReader<QueryMessage<AgentSimulatorRecordVideo>>,
    mut records: MessageWriter<RecordVideoRequest>,
) {
    for request in queries.read() {
        records.write(RecordVideoRequest {
            request_id: request.request_id.0,
            start: request.payload.start,
            output: request.payload.output.clone(),
        });
    }
}

fn route_visual_diff_queries(
    mut queries: PopulatedMessageReader<QueryMessage<AgentSimulatorVisualDiff>>,
    mut diffs: MessageWriter<VisualDiffToolRequest>,
) {
    for request in queries.read() {
        diffs.write(VisualDiffToolRequest {
            request_id: request.request_id.0,
            baseline: request.payload.baseline.clone(),
            current: request.payload.current.clone(),
            diff_output: request.payload.diff_output.clone(),
        });
    }
}

fn route_console_logs_queries(
    mut queries: PopulatedMessageReader<QueryMessage<AgentSimulatorConsoleLogs>>,
    mut logs: MessageWriter<ConsoleLogsToolRequest>,
) {
    for request in queries.read() {
        logs.write(ConsoleLogsToolRequest {
            request_id: request.request_id.0,
            seconds: request.payload.seconds,
            filter: request.payload.filter.clone(),
            limit: request.payload.limit as usize,
        });
    }
}

fn route_ui_config_queries(
    mut queries: PopulatedMessageReader<QueryMessage<AgentSimulatorUiConfig>>,
    mut configs: MessageWriter<UiConfigToolRequest>,
) {
    for request in queries.read() {
        configs.write(UiConfigToolRequest {
            request_id: request.request_id.0,
            appearance: request.payload.appearance.clone(),
            content_size: request.payload.content_size.clone(),
        });
    }
}

fn forward_control_responses(
    mut responses: PopulatedMessageReader<ControlResponse>,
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
    mut responses: PopulatedMessageReader<ScreenshotResponse>,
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
