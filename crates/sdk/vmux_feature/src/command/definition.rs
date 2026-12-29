use std::error::Error;
use std::fmt;

use bevy_ecs::prelude::*;
use vmux_api::JsonSchema;
use vmux_ecs::JsonArguments;

use super::runtime::CommandMessageBinding;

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
    pub(super) allow_agent: bool,
}

impl CommandMcp {
    pub fn new(description: impl Into<String>, input_schema: JsonSchema) -> Self {
        Self {
            description: description.into(),
            input_schema,
            allow_agent: false,
        }
    }

    pub fn allow_agent(mut self) -> Self {
        self.allow_agent = true;
        self
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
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

impl CommandDefinition {
    pub fn new(id: impl Into<String>, label: impl Into<String>, group: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            aliases: Vec::new(),
            label: label.into(),
            group: group.into(),
            group_message_ids: Vec::new(),
            accelerator: None,
            hidden: false,
            native_menu: false,
            shortcut_label: None,
            shortcuts: Vec::new(),
            toolbar: None,
            mcp: None,
        }
    }

    pub fn alias(mut self, alias: impl Into<String>) -> Self {
        self.aliases.push(alias.into());
        self
    }

    pub fn message<T>(self) -> (Self, CommandMessageBinding<T>)
    where
        T: Message + for<'a> TryFrom<&'a CommandInvocation>,
    {
        (self, CommandMessageBinding::new())
    }

    pub fn mcp(mut self, definition: CommandMcp) -> Self {
        self.mcp = Some(definition);
        self
    }

    pub fn expose_to_mcp(mut self) -> Self {
        self.mcp = Some(CommandMcp::new(self.label.clone(), JsonSchema::object()));
        self
    }

    pub fn allow_agent(mut self) -> Self {
        let mcp = self
            .mcp
            .as_mut()
            .expect("agent access requires an MCP command definition");
        mcp.allow_agent = true;
        self
    }

    pub fn accelerator(mut self, accelerator: impl Into<String>) -> Self {
        self.accelerator = Some(accelerator.into());
        self
    }

    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }

    pub fn native_menu(mut self, native_menu: bool) -> Self {
        self.native_menu = native_menu;
        self
    }

    pub fn with_shortcut_label(mut self, shortcut_label: impl Into<String>) -> Self {
        self.shortcut_label = Some(shortcut_label.into());
        self
    }

    pub fn direct(self, shortcut: impl Into<String>) -> Self {
        self.direct_when(shortcut, None::<String>)
    }

    pub fn direct_when(mut self, key: impl Into<String>, when: Option<impl Into<String>>) -> Self {
        let shortcut = CommandShortcut {
            chord: false,
            key: key.into(),
            when: when.map(Into::into),
            repeatable: false,
        };
        self.shortcuts.push(shortcut);
        self
    }

    pub fn chord(self, shortcut: impl Into<String>) -> Self {
        self.chord_when(shortcut, None::<String>)
    }

    pub fn chord_when(mut self, key: impl Into<String>, when: Option<impl Into<String>>) -> Self {
        let shortcut = CommandShortcut {
            chord: true,
            key: key.into(),
            when: when.map(Into::into),
            repeatable: false,
        };
        self.shortcuts.push(shortcut);
        self
    }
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

#[derive(Message, Clone, Debug, PartialEq)]
pub struct CommandInvocation {
    pub caller: Entity,
    pub id: String,
    pub arguments: JsonArguments,
}

impl CommandInvocation {
    pub fn new(caller: Entity, id: impl Into<String>) -> Self {
        Self {
            caller,
            id: id.into(),
            arguments: JsonArguments(serde_json::json!({})),
        }
    }

    pub fn with_arguments(mut self, arguments: serde_json::Value) -> Self {
        self.arguments = JsonArguments(arguments);
        self
    }

    pub fn for_user(
        definition: &CommandDefinition,
        caller: Entity,
        arguments: serde_json::Value,
    ) -> Result<Self, CommandInvocationError> {
        Self::validated(definition, caller, arguments, false)
    }

    pub fn for_agent(
        definition: &CommandDefinition,
        caller: Entity,
        arguments: serde_json::Value,
    ) -> Result<Self, CommandInvocationError> {
        Self::validated(definition, caller, arguments, true)
    }

    fn validated(
        definition: &CommandDefinition,
        caller: Entity,
        arguments: serde_json::Value,
        require_agent_access: bool,
    ) -> Result<Self, CommandInvocationError> {
        let Some(mcp) = &definition.mcp else {
            return Err(CommandInvocationError::UnknownCommand(
                definition.id.clone(),
            ));
        };
        if require_agent_access && !mcp.allow_agent {
            return Err(CommandInvocationError::AgentAccessDisabled);
        }
        mcp.input_schema
            .validate_value(&arguments)
            .map_err(|error| CommandInvocationError::InvalidArguments {
                id: definition.id.clone(),
                message: error.to_string(),
            })?;
        Ok(Self::new(caller, &definition.id).with_arguments(arguments))
    }
}

#[derive(EntityEvent)]
pub struct CommandDispatch {
    #[event_target]
    pub command: Entity,
    pub invocation: CommandInvocation,
}
