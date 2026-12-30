use std::path::PathBuf;

use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_ecs::system::SystemParam;
use serde_json::{Value, json};
use vmux_api::protocol::{AgentImage, ProcessId};
use vmux_ecs::cli::{CliArgValue, CliFlag, CliInvocation, CliOutcome};
use vmux_ecs::{JsonArguments, ProcessAnchor};

use crate::Invocation;

pub use vmux_ecs::cli::CliToolSet;

#[derive(Resource, Default, Clone, Debug)]
pub struct CliEnvAnchor(pub Option<String>);

#[derive(Component, Clone, Debug)]
pub struct CliToolCall {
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

#[derive(QueryFilter)]
pub struct CompletedCliTool {
    _completed: Added<CliToolCompleted>,
    _unrendered: Without<CliRenderedOutput>,
}

#[derive(SystemParam)]
pub struct CliResponder<'w, 's> {
    pub commands: Commands<'w, 's>,
    env_anchor: Option<Res<'w, CliEnvAnchor>>,
}

impl CliResponder<'_, '_> {
    pub fn fail(&mut self, invocation: Entity, json: bool, error: String) {
        if json {
            println!("{}", json!({ "ok": false, "error": error }));
            self.commands.entity(invocation).insert(CliOutcome(Ok(1)));
        } else {
            self.commands
                .entity(invocation)
                .insert(CliOutcome(Err(error)));
        }
    }

    pub fn prepare(
        &mut self,
        invocation_entity: Entity,
        invocation: &CliInvocation,
    ) -> Option<(bool, Option<ProcessId>, Option<String>)> {
        let json = CliFlag::from((invocation, "json")).0;
        let profile = CliArgValue::from((invocation, "profile"))
            .0
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let raw_anchor = CliArgValue::from((invocation, "anchor"))
            .0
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
            CliToolCall {
                invocation,
                command: command.to_string(),
                json,
                profile,
                out_path: None,
            },
            Name::new(tool.to_string()),
            JsonArguments(arguments),
            Invocation,
        ));
        if let Some(anchor) = anchor {
            request.insert(ProcessAnchor(anchor));
        }
        request.id()
    }
}
