use std::path::PathBuf;

use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_ecs::system::Command;
use serde_json::{Value, json};
use vmux_api::protocol::{AgentImage, ProcessId};
use vmux_ecs::cli::{CliArgValue, CliFlag, CliInvocation, CliOutcome};
use vmux_ecs::{JsonArguments, ProcessAnchor};

use crate::{CommandFallback, Invocation};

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

#[derive(Clone, Debug)]
pub struct CliPreparedCall {
    pub json: bool,
    pub anchor: Option<ProcessId>,
    pub profile: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CliPrepareError {
    pub json: bool,
    pub error: String,
}

impl TryFrom<(&CliInvocation, Option<&CliEnvAnchor>)> for CliPreparedCall {
    type Error = CliPrepareError;

    fn try_from(
        (invocation, env_anchor): (&CliInvocation, Option<&CliEnvAnchor>),
    ) -> Result<Self, Self::Error> {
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
            .or_else(|| env_anchor.and_then(|anchor| anchor.0.clone()));
        let anchor = match raw_anchor {
            Some(value) => match value.parse::<ProcessId>() {
                Ok(parsed) => Some(parsed),
                Err(_) => {
                    return Err(CliPrepareError {
                        json,
                        error: format!("invalid anchor process ID: {value}"),
                    });
                }
            },
            None => None,
        };
        Ok(Self {
            json,
            anchor,
            profile,
        })
    }
}

pub struct CliFail {
    pub invocation: Entity,
    pub json: bool,
    pub error: String,
}

impl From<(Entity, CliPrepareError)> for CliFail {
    fn from((invocation, error): (Entity, CliPrepareError)) -> Self {
        Self {
            invocation,
            json: error.json,
            error: error.error,
        }
    }
}

impl Command for CliFail {
    type Out = ();

    fn apply(self, world: &mut World) {
        if self.json {
            println!("{}", json!({ "ok": false, "error": self.error }));
            if let Ok(mut entity) = world.get_entity_mut(self.invocation) {
                entity.insert(CliOutcome(Ok(1)));
            }
        } else if let Ok(mut entity) = world.get_entity_mut(self.invocation) {
            entity.insert(CliOutcome(Err(self.error)));
        }
    }
}

pub struct CliToolSpawn {
    pub invocation: Entity,
    pub command: String,
    pub prepared: CliPreparedCall,
    pub tool: String,
    pub arguments: Value,
    pub fallback: bool,
}

impl Command for CliToolSpawn {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut request = world.spawn((
            CliToolCall {
                invocation: self.invocation,
                command: self.command,
                json: self.prepared.json,
                profile: self.prepared.profile,
                out_path: None,
            },
            Name::new(self.tool),
            JsonArguments(self.arguments),
            Invocation,
        ));
        if let Some(anchor) = self.prepared.anchor {
            request.insert(ProcessAnchor(anchor));
        }
        if self.fallback {
            request.insert(CommandFallback);
        }
    }
}
