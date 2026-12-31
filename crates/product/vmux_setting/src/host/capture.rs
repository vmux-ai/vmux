use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_api::protocol::{
    AgentImage, AgentPayload, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage,
};
use vmux_ecs::ToolCallSet;
use vmux_tool::{AddedTool, QueryCall, QueryMessage, ToolInputPlugin, ToolQueryPlugin};
use vmux_transport::ServiceRequest;

#[vmux_api::agent(Eq)]
struct AgentScreenshot {
    pane: Option<String>,
}

#[vmux_api::agent(Eq)]
struct AgentRecordStart {
    gif: bool,
    max_secs: u32,
    pane: Option<String>,
    show_cursor: bool,
}

#[vmux_api::agent(Eq)]
struct AgentRecordStop {
    dir: Option<String>,
    name: Option<String>,
}

pub struct CaptureToolPlugin;

impl Plugin for CaptureToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ToolInputPlugin::<ScreenshotTool>::default(),
            ToolInputPlugin::<RecordStartTool>::default(),
            ToolInputPlugin::<RecordStopTool>::default(),
            ToolQueryPlugin::<AgentScreenshot>::default(),
            ToolQueryPlugin::<AgentRecordStart>::default(),
            ToolQueryPlugin::<AgentRecordStop>::default(),
        ))
        .add_message::<ScreenshotRequest>()
        .add_message::<ScreenshotResponse>()
        .add_message::<RecordStartRequest>()
        .add_message::<RecordStartResponse>()
        .add_message::<RecordStopRequest>()
        .add_message::<RecordStopResponse>()
        .add_systems(
            Update,
            (screenshot, record_start, record_stop).in_set(ToolCallSet::Dispatch),
        )
        .add_systems(
            PostUpdate,
            (
                route_screenshot_queries,
                route_record_start_queries,
                route_record_stop_queries,
            ),
        )
        .add_systems(
            Update,
            (
                forward_screenshot_responses,
                forward_record_start_responses,
                forward_record_stop_responses,
            ),
        );
    }
}

#[derive(Message, Clone)]
pub struct ScreenshotRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
}

#[derive(Clone)]
pub struct ScreenshotImage {
    pub path: String,
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Message, Clone)]
pub struct ScreenshotResponse {
    pub request_id: [u8; 16],
    pub result: Result<ScreenshotImage, String>,
}

#[derive(Message, Clone)]
pub struct RecordStartRequest {
    pub request_id: [u8; 16],
    pub gif: bool,
    pub max_secs: u32,
    pub pane: Option<String>,
    pub show_cursor: bool,
}

#[derive(Message, Clone)]
pub struct RecordStartResponse {
    pub request_id: [u8; 16],
    pub result: Result<u32, String>,
}

#[derive(Message, Clone)]
pub struct RecordStopRequest {
    pub request_id: [u8; 16],
    pub dir: Option<String>,
    pub name: Option<String>,
}

#[derive(Clone)]
pub struct RecordingInfo {
    pub mp4_path: String,
    pub gif_path: Option<String>,
    pub duration_ms: u64,
    pub bytes: u64,
    pub auto_stopped: bool,
}

#[derive(Message, Clone)]
pub struct RecordStopResponse {
    pub request_id: [u8; 16],
    pub result: Result<RecordingInfo, String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScreenshotTool {
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordStartTool {
    #[serde(default)]
    gif: bool,
    max_secs: Option<u32>,
    target: Option<String>,
    show_cursor: Option<bool>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordStopTool {
    dir: Option<String>,
    name: Option<String>,
}

fn screenshot(
    mut commands: Commands,
    requests: Populated<(Entity, &ScreenshotTool), AddedTool<ScreenshotTool>>,
) {
    for (entity, args) in &requests {
        let pane = match &args.target {
            Some(value) => {
                let value = value.trim();
                if value.is_empty() {
                    None
                } else {
                    Some(value.to_string())
                }
            }
            None => None,
        };
        commands
            .entity(entity)
            .insert(QueryCall(AgentRequest::try_from(AgentPayload(
                &AgentScreenshot { pane },
            ))));
    }
}

fn record_start(
    mut commands: Commands,
    requests: Populated<(Entity, &RecordStartTool), AddedTool<RecordStartTool>>,
) {
    for (entity, args) in &requests {
        let pane = match &args.target {
            Some(value) => {
                let value = value.trim();
                if value.is_empty() {
                    None
                } else {
                    Some(value.to_string())
                }
            }
            None => None,
        };
        commands
            .entity(entity)
            .insert(QueryCall(AgentRequest::try_from(AgentPayload(
                &AgentRecordStart {
                    gif: args.gif,
                    max_secs: args.max_secs.unwrap_or(600),
                    pane,
                    show_cursor: args.show_cursor.unwrap_or(true),
                },
            ))));
    }
}

fn record_stop(
    mut commands: Commands,
    requests: Populated<(Entity, &RecordStopTool), AddedTool<RecordStopTool>>,
) {
    for (entity, args) in &requests {
        let dir = match &args.dir {
            Some(value) => {
                let value = value.trim();
                if value.is_empty() {
                    None
                } else {
                    Some(value.to_string())
                }
            }
            None => None,
        };
        let name = match &args.name {
            Some(value) => {
                let value = value.trim();
                if value.is_empty() {
                    None
                } else {
                    Some(value.to_string())
                }
            }
            None => None,
        };
        commands
            .entity(entity)
            .insert(QueryCall(AgentRequest::try_from(AgentPayload(
                &AgentRecordStop { dir, name },
            ))));
    }
}

fn route_screenshot_queries(
    mut requests: PopulatedMessageReader<QueryMessage<AgentScreenshot>>,
    mut writer: MessageWriter<ScreenshotRequest>,
) {
    for request in requests.read() {
        writer.write(ScreenshotRequest {
            request_id: request.request_id.0,
            pane: request.payload.pane.clone(),
        });
    }
}

fn route_record_start_queries(
    mut requests: PopulatedMessageReader<QueryMessage<AgentRecordStart>>,
    mut writer: MessageWriter<RecordStartRequest>,
) {
    for request in requests.read() {
        writer.write(RecordStartRequest {
            request_id: request.request_id.0,
            gif: request.payload.gif,
            max_secs: request.payload.max_secs,
            pane: request.payload.pane.clone(),
            show_cursor: request.payload.show_cursor,
        });
    }
}

fn route_record_stop_queries(
    mut requests: PopulatedMessageReader<QueryMessage<AgentRecordStop>>,
    mut writer: MessageWriter<RecordStopRequest>,
) {
    for request in requests.read() {
        writer.write(RecordStopRequest {
            request_id: request.request_id.0,
            dir: request.payload.dir.clone(),
            name: request.payload.name.clone(),
        });
    }
}

fn forward_screenshot_responses(
    mut responses: PopulatedMessageReader<ScreenshotResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let result = response.result.as_ref().map_or_else(
            |message| Err(message.clone()),
            |image| {
                Ok((
                    format!("saved {} ({}×{})", image.path, image.width, image.height),
                    AgentImage {
                        path: image.path.clone(),
                        png: image.png.clone(),
                        width: image.width,
                        height: image.height,
                    },
                ))
            },
        );
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((AgentRequestId(response.request_id), result)),
        )));
    }
}

fn forward_record_start_responses(
    mut responses: PopulatedMessageReader<RecordStartResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let result = response
            .result
            .clone()
            .map(|max_secs| format!("recording started, max {max_secs}s"));
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(AgentRequestId(response.request_id), result),
        )));
    }
}

fn forward_record_stop_responses(
    mut responses: PopulatedMessageReader<RecordStopResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let result = response.result.as_ref().map_or_else(
            |message| Err(message.clone()),
            |recording| {
                let secs = recording.duration_ms as f64 / 1000.0;
                let mut text = format!(
                    "recorded {secs:.1}s → {} ({} bytes)",
                    recording.mp4_path, recording.bytes
                );
                if let Some(gif) = &recording.gif_path {
                    text.push_str(&format!(" + {gif}"));
                }
                if recording.auto_stopped {
                    text.push_str(" (auto-stopped)");
                }
                Ok(text)
            },
        );
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(AgentRequestId(response.request_id), result),
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::JsonArguments;
    use vmux_manifest::manifest::ManifestPlugin;
    use vmux_tool::{Catalog, CatalogQuery, Invocation, ToolDispatchError, ToolRegistryPlugin};

    struct CaptureFixture;

    impl CaptureFixture {
        fn app() -> App {
            let mut app = App::new();
            app.add_plugins((
                ToolRegistryPlugin,
                ManifestPlugin::new(crate::Feature::MANIFEST),
                CaptureToolPlugin,
            ));
            app.update();
            app
        }

        fn definitions() -> Vec<String> {
            let mut app = Self::app();
            let request = app.world_mut().spawn(CatalogQuery).id();
            app.update();
            app.world_mut()
                .entity_mut(request)
                .take::<Catalog>()
                .unwrap()
                .0
                .into_iter()
                .map(|definition| definition.name)
                .collect()
        }

        fn dispatch(name: &str, arguments: serde_json::Value) -> Result<AgentRequest, String> {
            let mut app = Self::app();
            let request = app
                .world_mut()
                .spawn((
                    Name::new(name.to_string()),
                    JsonArguments(arguments),
                    Invocation,
                ))
                .id();
            app.update();
            if let Some(query) = app.world_mut().entity_mut(request).take::<QueryCall>() {
                return query.0;
            }
            let error = app
                .world_mut()
                .entity_mut(request)
                .take::<ToolDispatchError>()
                .unwrap();
            Err(error.0)
        }
    }

    #[test]
    fn manifest_registers_capture_tools() {
        let definitions = CaptureFixture::definitions();
        for expected in ["screenshot", "record_start", "record_stop"] {
            assert!(
                definitions.iter().any(|name| name == expected),
                "expected {expected} in {definitions:?}"
            );
        }
    }

    #[test]
    fn screenshot_dispatches_optional_pane() {
        let request = CaptureFixture::dispatch("screenshot", serde_json::json!({})).unwrap();
        assert_eq!(
            AgentPayload::<Option<AgentScreenshot>>::try_from(&request)
                .unwrap()
                .0,
            Some(AgentScreenshot { pane: None })
        );
        let request =
            CaptureFixture::dispatch("screenshot", serde_json::json!({"target": "pane:7"}))
                .unwrap();
        assert_eq!(
            AgentPayload::<Option<AgentScreenshot>>::try_from(&request)
                .unwrap()
                .0,
            Some(AgentScreenshot {
                pane: Some("pane:7".to_string()),
            })
        );
    }

    #[test]
    fn recording_dispatches_defaults_and_output() {
        let request = CaptureFixture::dispatch("record_start", serde_json::json!({})).unwrap();
        assert_eq!(
            AgentPayload::<Option<AgentRecordStart>>::try_from(&request)
                .unwrap()
                .0,
            Some(AgentRecordStart {
                gif: false,
                max_secs: 600,
                pane: None,
                show_cursor: true,
            })
        );
        let request = CaptureFixture::dispatch(
            "record_start",
            serde_json::json!({"gif": true, "max_secs": 30, "target": "pane:3", "show_cursor": false}),
        )
        .unwrap();
        assert_eq!(
            AgentPayload::<Option<AgentRecordStart>>::try_from(&request)
                .unwrap()
                .0,
            Some(AgentRecordStart {
                gif: true,
                max_secs: 30,
                pane: Some("pane:3".to_string()),
                show_cursor: false,
            })
        );
        let request = CaptureFixture::dispatch(
            "record_stop",
            serde_json::json!({"dir": "/tmp/out", "name": "feature-x"}),
        )
        .unwrap();
        assert_eq!(
            AgentPayload::<Option<AgentRecordStop>>::try_from(&request)
                .unwrap()
                .0,
            Some(AgentRecordStop {
                dir: Some("/tmp/out".to_string()),
                name: Some("feature-x".to_string()),
            })
        );
    }
}
