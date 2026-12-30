use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::Value;
use std::env;
use std::path::PathBuf;
use std::time::Duration;
use url::Url;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_api::target::TargetSpec;
use vmux_contract::{AgentOpenBeside, AgentPaneDirection};
use vmux_ecs::{ProcessAnchor, ToolCallSet};
use vmux_manifest::manifest::ManifestPlugin;
use vmux_tool::{
    AgentWorkingDirectory, CommandCall, CommandOutput, ExecutionContext, Executor, ToolInputPlugin,
};
use vmux_transport::service::{ServiceRpc, ServiceRpcCommand, ServiceRpcQuery};

pub struct FileToolPlugin;

impl Plugin for FileToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            ToolInputPlugin::<OpenFileTool>::default(),
        ))
        .add_systems(
            Update,
            (open_file_protocol, open_file_local).in_set(ToolCallSet::Dispatch),
        );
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

fn open_file_protocol(
    mut commands: Commands,
    executor: Executor,
    requests: Populated<
        (
            Entity,
            &Name,
            Option<&ProcessAnchor>,
            &OpenFileTool,
            &ExecutionContext,
        ),
        Added<OpenFileTool>,
    >,
) {
    for (entity, name, anchor, args, context) in &requests {
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let resolved_anchor = if let Some(raw_target) = target.as_deref() {
            if let Err(error) = TargetSpec::try_from(raw_target) {
                commands
                    .entity(entity)
                    .insert(CommandCall(Err(error.to_string())));
                continue;
            }
            anchor.map(|anchor| anchor.0)
        } else {
            match ProcessAnchor::required(anchor, name.as_str()) {
                Ok(anchor) => Some(anchor),
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CommandCall(Err(error.to_string())));
                    continue;
                }
            }
        };
        let requested = match PathBuf::try_from(OpenFileTarget(&args.path)) {
            Ok(path) => path,
            Err(error) => {
                commands.entity(entity).insert(CommandCall(Err(error)));
                continue;
            }
        };
        let direction = args.direction.map(AgentPaneDirection::from);
        let focus = args.focus;
        let profile = context.profile.clone();
        commands.entity(entity).insert(executor.spawn(async move {
            let scope = if resolved_anchor.is_none() && target.is_none() {
                env::current_dir()
                    .and_then(|path| path.canonicalize())
                    .map_err(|error| format!("cannot resolve current directory: {error}"))?
            } else {
                let socket = vmux_profile::ServicePaths::from(profile.as_deref()).socket();
                let rpc = ServiceRpc {
                    socket,
                    timeout: Duration::from_secs(60),
                };
                let result = ServiceRpcQuery {
                    rpc: &rpc,
                    query: AgentRequest::try_from(AgentPayload(&AgentWorkingDirectory {
                        anchor: resolved_anchor,
                        target: target.clone(),
                    }))?,
                }
                .await
                .map_err(|error| error.to_string())?;
                if result.is_error {
                    return Err(result.content);
                }
                PathBuf::from(result.content)
                    .canonicalize()
                    .map_err(|error| format!("cannot resolve agent working directory: {error}"))?
            };
            let canonical = requested
                .canonicalize()
                .ok()
                .filter(|path| path.starts_with(&scope))
                .ok_or_else(|| {
                    "open_file: path is outside the selected project; run `vmux project select` and wait for user approval first".to_string()
                })?;
            let url = Url::from_file_path(&canonical)
                .map(String::from)
                .map_err(|()| "open_file.path must be an absolute path".to_string())?;
            let command = AgentRequest::try_from(AgentPayload(&AgentOpenBeside {
                anchor: resolved_anchor,
                target,
                direction,
                url,
                focus,
            }))?;
            let socket = vmux_profile::ServicePaths::from(profile.as_deref()).socket();
            let rpc = ServiceRpc {
                socket,
                timeout: Duration::from_secs(60),
            };
            let result = ServiceRpcCommand {
                rpc: &rpc,
                request: command,
                anchor: resolved_anchor,
            }
            .await
            .map_err(|error| error.to_string())?;
            Value::try_from(CommandOutput(result))
        }));
    }
}

fn open_file_local(
    mut commands: Commands,
    requests: Populated<
        (Entity, &Name, Option<&ProcessAnchor>, &OpenFileTool),
        (Added<OpenFileTool>, Without<ExecutionContext>),
    >,
) {
    for (entity, name, anchor, args) in &requests {
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let command = (|| -> Result<AgentRequest, String> {
            let resolved_anchor = if let Some(raw_target) = target.as_deref() {
                TargetSpec::try_from(raw_target).map_err(|error| error.to_string())?;
                anchor.map(|anchor| anchor.0)
            } else {
                Some(
                    ProcessAnchor::required(anchor, name.as_str())
                        .map_err(|error| error.to_string())?,
                )
            };
            let requested = PathBuf::try_from(OpenFileTarget(&args.path))?;
            let scope = env::current_dir()
                .and_then(|path| path.canonicalize())
                .map_err(|error| format!("cannot resolve current directory: {error}"))?;
            let canonical = requested
                .canonicalize()
                .ok()
                .filter(|path| path.starts_with(&scope))
                .ok_or_else(|| {
                    "open_file: path is outside the selected project; run `vmux project select` and wait for user approval first".to_string()
                })?;
            let url = Url::from_file_path(&canonical)
                .map(String::from)
                .map_err(|()| "open_file.path must be an absolute path".to_string())?;
            AgentRequest::try_from(AgentPayload(&AgentOpenBeside {
                anchor: resolved_anchor,
                target,
                direction: args.direction.map(AgentPaneDirection::from),
                url,
                focus: args.focus,
            }))
        })();
        commands.entity(entity).insert(CommandCall(command));
    }
}

struct OpenFileTarget<'a>(&'a str);

impl TryFrom<OpenFileTarget<'_>> for PathBuf {
    type Error = String;

    fn try_from(target: OpenFileTarget<'_>) -> Result<Self, Self::Error> {
        let raw = target.0.trim();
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
            Self::from(raw)
        };
        if !path.is_absolute() {
            return Err("open_file.path must be an absolute path".to_string());
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_file_target_parses_file_urls_and_encodes_reserved_chars() {
        let parsed = PathBuf::try_from(OpenFileTarget(
            "file:///tmp/dir%20with%20space/a%23b%3Fc.rs",
        ))
        .unwrap();
        assert_eq!(parsed, PathBuf::from("/tmp/dir with space/a#b?c.rs"));

        let encoded = Url::from_file_path(&parsed).map(String::from).unwrap();
        assert_eq!(encoded, "file:///tmp/dir%20with%20space/a%23b%3Fc.rs");

        assert!(PathBuf::try_from(OpenFileTarget("relative/file.rs")).is_err());
        assert!(PathBuf::try_from(OpenFileTarget("   ")).is_err());
        assert!(PathBuf::try_from(OpenFileTarget("あいう/file.rs")).is_err());
        assert_eq!(
            PathBuf::try_from(OpenFileTarget("/日本語/file.rs")).unwrap(),
            PathBuf::from("/日本語/file.rs")
        );
    }
}
