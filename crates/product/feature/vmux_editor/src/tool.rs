use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::Value;
use std::env;
use std::path::{Path, PathBuf};
use std::time::Duration;
use url::Url;
use vmux_api::protocol::{AgentPayload, AgentRequest, ProcessId};
use vmux_api::target::TargetSpec;
use vmux_contract::{AgentOpenBeside, AgentPaneDirection};
use vmux_ecs::{ProcessAnchor, ToolCallSet};
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{
    AgentWorkingDirectory, CommandCall, CommandOutput, ExecutionContext, Executor, ToolInputPlugin,
};
use vmux_transport::service::ServiceRpc;

pub struct FileToolPlugin;

impl Plugin for FileToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            ToolInputPlugin::<OpenFileTool>::default(),
        ))
        .add_systems(Update, open_file.in_set(ToolCallSet::Dispatch));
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

impl From<PaneDirection> for AgentPaneDirection {
    fn from(direction: PaneDirection) -> Self {
        match direction {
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
    #[serde(default)]
    target: Option<String>,
}

fn open_file(
    mut commands: Commands,
    executor: Executor,
    requests: Populated<
        (Entity, &Name, Option<&ProcessAnchor>, &OpenFileTool),
        Added<OpenFileTool>,
    >,
    protocol_requests: Query<&ExecutionContext>,
) {
    for (entity, name, anchor, args) in &requests {
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let parsed = (|| -> Result<(Option<ProcessId>, Option<String>, PathBuf), String> {
            let resolved_anchor = if let Some(raw_target) = target.as_deref() {
                TargetSpec::parse(raw_target).map_err(|error| error.to_string())?;
                anchor.map(|anchor| anchor.0)
            } else {
                Some(
                    ProcessAnchor::required(anchor, name.as_str())
                        .map_err(|error| error.to_string())?,
                )
            };
            let path = OpenFileTarget(&args.path).parse_path()?;
            Ok((resolved_anchor, target, path))
        })();
        match parsed {
            Ok((anchor, target, requested)) if protocol_requests.contains(entity) => {
                let direction = args.direction.map(AgentPaneDirection::from);
                let focus = args.focus;
                let profile = protocol_requests
                    .get(entity)
                    .ok()
                    .and_then(|request| request.profile.clone());
                commands.entity(entity).insert(executor.spawn(async move {
                    let execution = FileToolExecution {
                        anchor,
                        target: target.as_deref(),
                        profile: profile.as_deref(),
                    };
                    let canonical = execution.scoped_path(&requested, "open_file").await?;
                    let url = OpenFileTarget::file_url(&canonical)?;
                    let command = AgentRequest::try_from(AgentPayload(&AgentOpenBeside {
                        anchor,
                        target: target.clone(),
                        direction,
                        url,
                        focus,
                    }))?;
                    execution.send(command).await
                }));
            }
            Ok((anchor, target, requested)) => {
                let command = OpenFileTarget::scoped_cwd_path(&requested)
                    .and_then(|canonical| OpenFileTarget::file_url(&canonical))
                    .and_then(|url| {
                        AgentRequest::try_from(AgentPayload(&AgentOpenBeside {
                            anchor,
                            target,
                            direction: args.direction.map(AgentPaneDirection::from),
                            url,
                            focus: args.focus,
                        }))
                    });
                commands.entity(entity).insert(CommandCall(command));
            }
            Err(error) => {
                commands.entity(entity).insert(CommandCall(Err(error)));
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

    fn resolve_path(scope: &Path, requested: &Path) -> Option<PathBuf> {
        let path = if requested.is_absolute() {
            requested.to_path_buf()
        } else {
            scope.join(requested)
        };
        let path = path.canonicalize().ok()?;
        path.starts_with(scope).then_some(path)
    }

    fn scoped_cwd_path(requested: &Path) -> Result<PathBuf, String> {
        let scope = env::current_dir()
            .and_then(|path| path.canonicalize())
            .map_err(|error| format!("cannot resolve current directory: {error}"))?;
        Self::resolve_path(&scope, requested).ok_or_else(|| {
            "open_file: path is outside the selected project; run `vmux project select` and wait for user approval first".to_string()
        })
    }

    fn file_url(path: &Path) -> Result<String, String> {
        Url::from_file_path(path)
            .map(String::from)
            .map_err(|()| "open_file.path must be an absolute path".to_string())
    }
}

struct FileToolExecution<'a> {
    anchor: Option<ProcessId>,
    target: Option<&'a str>,
    profile: Option<&'a str>,
}

impl FileToolExecution<'_> {
    async fn working_directory(&self) -> Result<PathBuf, String> {
        if self.anchor.is_none() && self.target.is_none() {
            return env::current_dir()
                .and_then(|path| path.canonicalize())
                .map_err(|error| format!("cannot resolve current directory: {error}"));
        }
        let socket = vmux_profile::ServicePaths::from(self.profile).socket();
        let result = ServiceRpc::new(socket, Duration::from_secs(60))
            .query(AgentRequest::try_from(AgentPayload(
                &AgentWorkingDirectory {
                    anchor: self.anchor,
                    target: self.target.map(str::to_string),
                },
            ))?)
            .await
            .map_err(|error| error.to_string())?;
        if result.is_error {
            return Err(result.content);
        }
        PathBuf::from(result.content)
            .canonicalize()
            .map_err(|error| format!("cannot resolve agent working directory: {error}"))
    }

    async fn scoped_path(&self, requested: &Path, tool: &str) -> Result<PathBuf, String> {
        let scope = self.working_directory().await?;
        OpenFileTarget::resolve_path(&scope, requested).ok_or_else(|| {
            format!(
                "{tool}: path is outside the selected project; run `vmux project select` and wait for user approval first"
            )
        })
    }

    async fn send(&self, request: AgentRequest) -> Result<Value, String> {
        let socket = vmux_profile::ServicePaths::from(self.profile).socket();
        let result = ServiceRpc::new(socket, Duration::from_secs(60))
            .command(request, self.anchor)
            .await
            .map_err(|error| error.to_string())?;
        Value::try_from(CommandOutput(result))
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
