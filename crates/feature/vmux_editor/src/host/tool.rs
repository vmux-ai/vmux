use bevy::prelude::*;
use bevy::prelude::{App, Commands, Plugin};
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use vmux_api::protocol::{AgentRequest, AgentRequestId, ClientMessage, ProcessId, ServiceMessage};
use vmux_ecs::ProcessAnchor;
use vmux_feature::manifest::FeaturePlugin;
use vmux_layout::{AgentOpenBeside, AgentPaneDirection};
use vmux_mcp::protocol::{McpExecution, McpRequest};
use vmux_tool::{AgentWorkingDirectory, ToolCommand, ToolDispatchSet};
use vmux_transport::service::ServiceConnection;

pub struct FileToolPlugin;

impl Plugin for FileToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .add_systems(Update, open_file.in_set(ToolDispatchSet));
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum PaneDirection {
    Top,
    Right,
    Bottom,
    Left,
}

impl PaneDirection {
    fn into_agent(self) -> AgentPaneDirection {
        match self {
            PaneDirection::Top => AgentPaneDirection::Top,
            PaneDirection::Right => AgentPaneDirection::Right,
            PaneDirection::Bottom => AgentPaneDirection::Bottom,
            PaneDirection::Left => AgentPaneDirection::Left,
        }
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenFileTool {
    path: String,
    direction: Option<PaneDirection>,
    #[serde(default)]
    focus: bool,
}

fn open_file(
    mut commands: Commands,
    requests: Query<(Entity, &Name, Option<&ProcessAnchor>, &OpenFileTool), Added<OpenFileTool>>,
    protocol_requests: Query<&McpRequest>,
) {
    for (entity, name, anchor, args) in &requests {
        let command = ProcessAnchor::required(anchor, name.as_str()).and_then(|anchor| {
            let path = args.path.trim();
            if path.is_empty() {
                return Err("open_file.path is empty".to_string());
            }
            let url = if path.starts_with("file:") {
                path.to_string()
            } else {
                format!("file://{path}")
            };
            AgentRequest::encode(&AgentOpenBeside {
                anchor,
                direction: args.direction.map(PaneDirection::into_agent),
                url,
                focus: args.focus,
            })
        });
        match command {
            Ok(command) if protocol_requests.contains(entity) => {
                let requested = args.path.clone();
                let anchor = anchor.map(|anchor| anchor.0);
                let profile = protocol_requests
                    .get(entity)
                    .ok()
                    .and_then(|request| request.profile().map(str::to_string));
                commands
                    .entity(entity)
                    .insert(McpExecution::new(async move {
                        if !Path::new(&requested).is_absolute() {
                            return Err("open_file.path must be an absolute path".to_string());
                        }
                        FileToolExecution::scoped_path(
                            anchor,
                            Path::new(&requested),
                            "open_file",
                            profile.as_deref(),
                        )
                        .await?;
                        FileToolExecution::send(command, anchor, profile.as_deref()).await
                    }));
            }
            command => {
                commands.entity(entity).insert(ToolCommand(command));
            }
        }
    }
}

struct FileToolExecution;

impl FileToolExecution {
    async fn working_directory(
        anchor: Option<ProcessId>,
        profile: Option<&str>,
    ) -> Result<PathBuf, String> {
        let Some(anchor) = anchor else {
            return std::env::current_dir()
                .and_then(|path| path.canonicalize())
                .map_err(|error| format!("cannot resolve current directory: {error}"));
        };
        let connection = ServiceConnection::connect_for_profile(profile)
            .await
            .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
        let request_id = AgentRequestId::new();
        connection
            .send(&ClientMessage::AgentQuery {
                request_id,
                query: AgentRequest::encode(&AgentWorkingDirectory { anchor })?,
            })
            .await
            .map_err(|error| format!("cannot send query: {error}"))?;
        loop {
            let Some(message) = connection
                .recv()
                .await
                .map_err(|error| format!("cannot read query response: {error}"))?
            else {
                return Err("vmux_service disconnected".to_string());
            };
            match message {
                ServiceMessage::AgentQueryResult(result) if result.request_id == request_id => {
                    if result.is_error {
                        return Err(result.content);
                    }
                    return PathBuf::from(result.content)
                        .canonicalize()
                        .map_err(|error| {
                            format!("cannot resolve agent working directory: {error}")
                        });
                }
                ServiceMessage::Error { message } => return Err(message),
                _ => {}
            }
        }
    }

    fn resolve_path(scope: &Path, requested: &Path) -> Option<PathBuf> {
        let path = if requested.is_absolute() {
            requested.to_path_buf()
        } else {
            scope.join(requested)
        };
        let path = path.canonicalize().ok()?;
        path.starts_with(scope).then_some(path)
    }

    async fn scoped_path(
        anchor: Option<ProcessId>,
        requested: &Path,
        tool: &str,
        profile: Option<&str>,
    ) -> Result<PathBuf, String> {
        let scope = Self::working_directory(anchor, profile).await?;
        Self::resolve_path(&scope, requested).ok_or_else(|| {
            format!(
                "{tool}: path is outside the selected project; run `vmux project select` and wait for user approval first"
            )
        })
    }

    async fn send(
        request: AgentRequest,
        anchor: Option<ProcessId>,
        profile: Option<&str>,
    ) -> Result<Value, String> {
        let request_id = AgentRequestId::new();
        let connection = ServiceConnection::connect_for_profile(profile)
            .await
            .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
        connection
            .send(&ClientMessage::AgentRequest {
                request_id,
                anchor,
                request,
            })
            .await
            .map_err(|error| format!("cannot send agent command: {error}"))?;
        loop {
            let Some(message) = connection
                .recv()
                .await
                .map_err(|error| format!("cannot read service response: {error}"))?
            else {
                return Err("vmux_service disconnected".to_string());
            };
            match message {
                ServiceMessage::AgentCommandResult {
                    request_id: received,
                    result,
                } if received == request_id => {
                    return vmux_mcp::protocol::McpResponse::command_result(result);
                }
                ServiceMessage::Error { message } => return Err(message),
                _ => {}
            }
        }
    }
}
