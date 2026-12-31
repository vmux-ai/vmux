use std::error::Error;
use std::fmt;
use std::io::{self, BufRead, Read};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Command;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use vmux_api::protocol::{AgentCommandResult, ProcessId, ServiceMessage};
use vmux_ecs::{HostShell, JsonArguments, ProcessAnchor};
use vmux_tool::{
    AcpSessionContext, AcpTerminalContext, CatalogQuery, CommandFallback, CommandOutput, Invocation,
};

use crate::disclosure::ToolDisclosureMode;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpCommandError {
    Failed(String),
}

impl fmt::Display for McpCommandError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(message) => formatter.write_str(message),
        }
    }
}

impl Error for McpCommandError {}

pub struct Response(pub Value);

impl From<&str> for Response {
    fn from(message: &str) -> Self {
        Self(json!({ "isError": true, "content": [{ "type": "text", "text": message }] }))
    }
}

impl TryFrom<AgentCommandResult> for Response {
    type Error = McpCommandError;

    fn try_from(result: AgentCommandResult) -> Result<Self, Self::Error> {
        Value::try_from(CommandOutput(result))
            .map(Self)
            .map_err(McpCommandError::Failed)
    }
}

impl From<ServiceMessage> for Response {
    fn from(response: ServiceMessage) -> Self {
        let ServiceMessage::AgentQueryResult(result) = response else {
            return Self::from("unexpected agent query response");
        };
        if result.is_error {
            return Self::from(result.content.as_str());
        }
        let mut content = vec![json!({"type": "text", "text": result.content})];
        if let Some(image) = result.image {
            let data = STANDARD.encode(&image.png);
            content.push(json!({ "type": "image", "data": data, "mimeType": "image/png" }));
        }
        Self(json!({"content": content}))
    }
}

#[derive(Component, Clone)]
pub(crate) struct McpConfig {
    pub(crate) anchor: Option<ProcessId>,
    pub(crate) profile: Option<String>,
    pub(crate) acp_session: bool,
    pub(crate) acp_terminals: bool,
    pub(crate) run_block_timeout: Duration,
    pub(crate) shell: String,
    pub(crate) external_only: bool,
    pub(crate) gateway: Option<crate::GatewayHandle>,
}

pub(crate) struct ParsedCallTool;

impl TryFrom<(&Value, &mut String, &mut Value)> for ParsedCallTool {
    type Error = String;

    fn try_from(
        (params, out_name, out_arguments): (&Value, &mut String, &mut Value),
    ) -> Result<Self, Self::Error> {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return Err("tools/call missing name".into());
        };
        let arguments = params
            .get("arguments")
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or_else(|| json!({}));
        if name != ToolDisclosureMode::CALL_TOOL {
            *out_name = name.to_string();
            *out_arguments = arguments;
            return Ok(Self);
        }
        let Some(object) = arguments.as_object() else {
            return Err("vmux_call_tool arguments must be a JSON object".to_string());
        };
        for key in object.keys() {
            if key != "name" && key != "arguments" {
                return Err(format!("vmux_call_tool: unknown field `{key}`"));
            }
        }
        let Some(name) = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return Err("vmux_call_tool missing required string field `name`".to_string());
        };
        if matches!(
            name,
            ToolDisclosureMode::LIST_TOOLS
                | ToolDisclosureMode::DESCRIBE_TOOLS
                | ToolDisclosureMode::CALL_TOOL
        ) {
            let call = ToolDisclosureMode::CALL_TOOL;
            return Err(format!(
                "meta-tool {name} must be invoked directly, not via {call}"
            ));
        }
        let target_arguments = match object.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(Value::Object(map)) => Value::Object(map.clone()),
            Some(_) => return Err("vmux_call_tool field `arguments` must be a JSON object".into()),
        };
        *out_name = name.to_string();
        *out_arguments = target_arguments;
        Ok(Self)
    }
}

pub(crate) struct AttachCatalog {
    pub(crate) entity: Entity,
    pub(crate) config: McpConfig,
}

impl Command for AttachCatalog {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Ok(mut request) = world.get_entity_mut(self.entity) else {
            return;
        };
        request.insert((CatalogQuery, HostShell(self.config.shell)));
        if self.config.acp_session {
            request.insert(AcpSessionContext);
        }
        if self.config.acp_terminals {
            request.insert(AcpTerminalContext);
        }
    }
}

pub(crate) struct AttachInvocation {
    pub(crate) entity: Entity,
    pub(crate) config: McpConfig,
    pub(crate) name: String,
    pub(crate) arguments: Value,
}

impl Command for AttachInvocation {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Ok(mut request) = world.get_entity_mut(self.entity) else {
            return;
        };
        request.insert((
            Name::new(self.name),
            JsonArguments(self.arguments),
            HostShell(self.config.shell),
            Invocation,
            CommandFallback,
        ));
        if let Some(anchor) = self.config.anchor {
            request.insert(ProcessAnchor(anchor));
        }
        if self.config.acp_session {
            request.insert(AcpSessionContext);
        }
        if self.config.acp_terminals {
            request.insert(AcpTerminalContext);
        }
    }
}

#[derive(Component, Clone)]
pub(crate) struct McpRuntime(pub(crate) Handle);

#[derive(Message)]
pub(crate) struct McpInput(pub(crate) Value);

#[derive(Message)]
pub(crate) struct McpOutput(pub(crate) Value);

impl McpInput {
    const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;
}

pub(crate) struct ReadMcpInput(pub(crate) Option<McpInput>);

impl TryFrom<&mut dyn BufRead> for ReadMcpInput {
    type Error = io::Error;

    fn try_from(mut reader: &mut dyn BufRead) -> Result<Self, Self::Error> {
        let mut line = String::new();
        loop {
            line.clear();
            let read = Read::take(&mut reader, McpInput::MAX_MESSAGE_BYTES as u64 + 1)
                .read_line(&mut line)?;
            if read == 0 {
                return Ok(Self(None));
            }
            if line.len() > McpInput::MAX_MESSAGE_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "MCP message exceeds size limit",
                ));
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let value = serde_json::from_str(trimmed)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            return Ok(Self(Some(McpInput(value))));
        }
    }
}

#[derive(Component)]
pub(crate) struct McpRequestId(pub(crate) Value);

#[derive(Component)]
pub(crate) struct McpMethod(pub(crate) String);

#[derive(Component)]
pub(crate) struct McpParams(pub(crate) Value);

#[derive(Component)]
pub(crate) struct McpRequestSequence(pub(crate) u64);

#[derive(Component)]
pub(crate) struct McpRouted;

#[derive(Component)]
pub(crate) struct McpOutcome(pub(crate) Result<Value, String>);

#[derive(Component)]
pub(crate) struct McpProtocolError {
    pub(crate) code: i64,
    pub(crate) message: String,
}
