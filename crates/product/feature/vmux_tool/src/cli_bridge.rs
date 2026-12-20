use std::path::PathBuf;

use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde_json::{Value, json};
use vmux_api::protocol::{AgentImage, ProcessId};
use vmux_ecs::cli::{CliInvocation, CliInvocationOps, CliResult};
use vmux_ecs::{JsonArguments, ProcessAnchor};

use crate::ToolInvocation;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
pub enum CliToolSet {
    Decode,
    DecodeFlush,
    Route,
    RouteFlush,
    Start,
    Poll,
    PollFlush,
    Format,
    FormatFlush,
    FormatFallback,
    FormatFallbackFlush,
    Finish,
}

#[derive(Resource, Default, Clone, Debug)]
pub struct CliEnvAnchor(pub Option<String>);

#[derive(Component, Clone, Debug)]
pub struct CliToolRequest {
    pub invocation: Entity,
    pub command: String,
    pub json: bool,
    pub profile: Option<String>,
    pub out_path: Option<PathBuf>,
}

#[derive(Component, Clone, Debug)]
pub struct CliToolCompleted {
    pub text: String,
    pub image: Option<AgentImage>,
    pub command_ok: bool,
}

#[derive(Component, Clone, Debug)]
pub struct CliRenderedOutput(pub Result<String, String>);

pub type CompletedCliTool = (Added<CliToolCompleted>, Without<CliRenderedOutput>);

#[derive(SystemParam)]
pub struct CliResponder<'w, 's> {
    pub commands: Commands<'w, 's>,
    env_anchor: Option<Res<'w, CliEnvAnchor>>,
}

impl CliResponder<'_, '_> {
    pub fn fail(&mut self, invocation: Entity, json: bool, error: String) {
        if json {
            println!("{}", json!({ "ok": false, "error": error }));
            self.commands.entity(invocation).insert(CliResult(Ok(1)));
        } else {
            self.commands
                .entity(invocation)
                .insert(CliResult(Err(error)));
        }
    }

    pub fn prepare(
        &mut self,
        invocation_entity: Entity,
        invocation: &CliInvocation,
    ) -> Option<(bool, Option<ProcessId>, Option<String>)> {
        let ops = CliInvocationOps(invocation);
        let json = ops.flag("json");
        let profile = ops
            .value("profile")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let raw_anchor = ops
            .value("anchor")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .or_else(|| {
                self.env_anchor
                    .as_deref()
                    .and_then(|anchor| anchor.0.clone())
            });
        let anchor = match raw_anchor {
            Some(value) => match value.parse::<ProcessId>() {
                Ok(parsed) => Some(parsed),
                Err(_) => {
                    self.fail(
                        invocation_entity,
                        json,
                        format!("invalid anchor process ID: {value}"),
                    );
                    return None;
                }
            },
            None => None,
        };
        Some((json, anchor, profile))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_tool(
        &mut self,
        invocation: Entity,
        command: &str,
        json: bool,
        anchor: Option<ProcessId>,
        profile: Option<String>,
        tool: &str,
        arguments: Value,
    ) -> Entity {
        let mut request = self.commands.spawn((
            CliToolRequest {
                invocation,
                command: command.to_string(),
                json,
                profile,
                out_path: None,
            },
            Name::new(tool.to_string()),
            JsonArguments(arguments),
            ToolInvocation,
        ));
        if let Some(anchor) = anchor {
            request.insert(ProcessAnchor(anchor));
        }
        request.id()
    }
}
