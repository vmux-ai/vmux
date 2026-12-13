use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use url::Url;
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
        let parsed = ProcessAnchor::required(anchor, name.as_str()).and_then(|anchor| {
            OpenFileTarget(&args.path)
                .parse_path()
                .map(|path| (anchor, path))
        });
        match parsed {
            Ok((anchor, requested)) if protocol_requests.contains(entity) => {
                let direction = args.direction.map(PaneDirection::into_agent);
                let focus = args.focus;
                let profile = protocol_requests
                    .get(entity)
                    .ok()
                    .and_then(|request| request.profile.clone());
                commands
                    .entity(entity)
                    .insert(McpExecution::new(async move {
                        let canonical = FileToolExecution::scoped_path(
                            Some(anchor),
                            &requested,
                            "open_file",
                            profile.as_deref(),
                        )
                        .await?;
                        let url = OpenFileTarget::file_url(&canonical)?;
                        let command = AgentRequest::encode(&AgentOpenBeside {
                            anchor,
                            direction,
                            url,
                            focus,
                        })?;
                        FileToolExecution::send(command, Some(anchor), profile.as_deref()).await
                    }));
            }
            Ok((anchor, requested)) => {
                let command = OpenFileTarget::scoped_cwd_path(&requested)
                    .and_then(|canonical| OpenFileTarget::file_url(&canonical))
                    .and_then(|url| {
                        AgentRequest::encode(&AgentOpenBeside {
                            anchor,
                            direction: args.direction.map(PaneDirection::into_agent),
                            url,
                            focus: args.focus,
                        })
                    });
                commands.entity(entity).insert(ToolCommand(command));
            }
            Err(error) => {
                commands.entity(entity).insert(ToolCommand(Err(error)));
            }
        }
    }
}

struct OpenFileTarget<'a>(&'a str);

impl OpenFileTarget<'_> {
    fn parse_path(&self) -> Result<PathBuf, String> {
        let raw = self.0.trim();
        if raw.is_empty() {
            return Err("open_file.path is empty".to_string());
        }
        let path = if raw
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file:"))
        {
            let parsed = Url::parse(raw)
                .map_err(|error| format!("open_file.path is not a valid file URL: {error}"))?;
            parsed
                .to_file_path()
                .map_err(|()| "open_file.path must be a local file URL".to_string())?
        } else {
            PathBuf::from(raw)
        };
        if !path.is_absolute() {
            return Err("open_file.path must be an absolute path".to_string());
        }
        Ok(path)
    }

    fn scoped_cwd_path(requested: &Path) -> Result<PathBuf, String> {
        let scope = std::env::current_dir()
            .and_then(|path| path.canonicalize())
            .map_err(|error| format!("cannot resolve current directory: {error}"))?;
        FileToolExecution::resolve_path(&scope, requested).ok_or_else(|| {
            "open_file: path is outside the selected project; run `vmux project select` and wait for user approval first".to_string()
        })
    }

    fn file_url(path: &Path) -> Result<String, String> {
        Url::from_file_path(path)
            .map(String::from)
            .map_err(|()| "open_file.path must be an absolute path".to_string())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_file_target_parses_file_urls_and_encodes_reserved_chars() {
        let parsed = OpenFileTarget("file:///tmp/dir%20with%20space/a%23b%3Fc.rs")
            .parse_path()
            .unwrap();
        assert_eq!(parsed, PathBuf::from("/tmp/dir with space/a#b?c.rs"));

        let encoded = OpenFileTarget::file_url(&parsed).unwrap();
        assert_eq!(encoded, "file:///tmp/dir%20with%20space/a%23b%3Fc.rs");

        assert!(OpenFileTarget("relative/file.rs").parse_path().is_err());
        assert!(OpenFileTarget("   ").parse_path().is_err());
        assert!(OpenFileTarget("あいう/file.rs").parse_path().is_err());
        assert_eq!(
            OpenFileTarget("/日本語/file.rs").parse_path().unwrap(),
            PathBuf::from("/日本語/file.rs")
        );
    }
}
