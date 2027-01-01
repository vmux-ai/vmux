use std::error::Error;
use std::fmt;

use bevy_ecs::prelude::*;
use vmux_api::{JsonSchema, JsonSchemaValueCheck};
use vmux_ecs::JsonArguments;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CommandShortcut {
    pub chord: bool,
    pub key: String,
    pub when: Option<String>,
    #[serde(default)]
    pub repeatable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandMcp {
    pub description: String,
    pub input_schema: JsonSchema,
    pub allow_agent: bool,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandDefinition {
    pub id: String,
    pub aliases: Vec<String>,
    pub label: String,
    pub group: String,
    pub group_message_ids: Vec<String>,
    pub accelerator: Option<String>,
    pub hidden: bool,
    pub native_menu: bool,
    pub shortcut_label: Option<String>,
    pub shortcuts: Vec<CommandShortcut>,
    pub toolbar: Option<CommandToolbar>,
    pub mcp: Option<CommandMcp>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandToolbar {
    pub icon: vmux_api::BuiltinIcon,
    pub rank: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandInvocationError {
    UnknownCommand(String),
    AgentAccessDisabled,
    InvalidArguments { id: String, message: String },
}

impl fmt::Display for CommandInvocationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCommand(id) => write!(f, "unknown app command: {id}"),
            Self::AgentAccessDisabled => {
                f.write_str("focus-changing app command is disabled for agents")
            }
            Self::InvalidArguments { id, message } => {
                write!(f, "{id}: invalid arguments: {message}")
            }
        }
    }
}

impl Error for CommandInvocationError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandCaller {
    User,
    Agent,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct CommandInvocation {
    pub caller: Entity,
    pub id: String,
    pub arguments: JsonArguments,
}

impl From<(Entity, &str)> for CommandInvocation {
    fn from((caller, id): (Entity, &str)) -> Self {
        Self {
            caller,
            id: id.to_string(),
            arguments: JsonArguments(serde_json::json!({})),
        }
    }
}

impl From<(Entity, String)> for CommandInvocation {
    fn from((caller, id): (Entity, String)) -> Self {
        Self {
            caller,
            id,
            arguments: JsonArguments(serde_json::json!({})),
        }
    }
}

impl From<(Entity, &String)> for CommandInvocation {
    fn from((caller, id): (Entity, &String)) -> Self {
        Self::from((caller, id.as_str()))
    }
}

impl TryFrom<(&CommandDefinition, Entity, serde_json::Value, CommandCaller)> for CommandInvocation {
    type Error = CommandInvocationError;

    fn try_from(
        (definition, caller, arguments, kind): (
            &CommandDefinition,
            Entity,
            serde_json::Value,
            CommandCaller,
        ),
    ) -> Result<Self, Self::Error> {
        let Some(mcp) = &definition.mcp else {
            return Err(CommandInvocationError::UnknownCommand(
                definition.id.clone(),
            ));
        };
        if kind == CommandCaller::Agent && !mcp.allow_agent {
            return Err(CommandInvocationError::AgentAccessDisabled);
        }
        <()>::try_from(JsonSchemaValueCheck(&mcp.input_schema, &arguments)).map_err(|error| {
            CommandInvocationError::InvalidArguments {
                id: definition.id.clone(),
                message: error.to_string(),
            }
        })?;
        Ok(Self {
            caller,
            id: definition.id.clone(),
            arguments: JsonArguments(arguments),
        })
    }
}

#[derive(EntityEvent)]
pub struct CommandDispatch {
    #[event_target]
    pub command: Entity,
    pub invocation: CommandInvocation,
}
