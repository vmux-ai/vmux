use std::future::Future;
use std::io::{self, BufRead};
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde_json::{Value, json};
use vmux_api::protocol::ProcessId;
use vmux_ecs::{HostShell, JsonArguments, ProcessAnchor};
use vmux_tool::{
    AcpSessionContext, AcpTerminalContext, ToolCatalogRequest, ToolCommandFallback, ToolInvocation,
};

use crate::disclosure::ToolDisclosureMode;

#[derive(Component, Clone)]
pub(crate) struct McpConfig {
    pub(crate) anchor: Option<ProcessId>,
    pub(crate) acp_session: bool,
    pub(crate) acp_terminals: bool,
    pub(crate) run_block_timeout: Duration,
    pub(crate) shell: String,
}

#[derive(SystemParam)]
pub(crate) struct RequestRouter<'w, 's> {
    pub(crate) commands: Commands<'w, 's>,
    pub(crate) configs: Query<'w, 's, &'static McpConfig>,
}

impl RequestRouter<'_, '_> {
    pub(crate) fn attach_catalog(&mut self, entity: Entity, config: &McpConfig) {
        let mut request = self.commands.entity(entity);
        request.insert((ToolCatalogRequest, HostShell(config.shell.clone())));
        if config.acp_session {
            request.insert(AcpSessionContext);
        }
        if config.acp_terminals {
            request.insert(AcpTerminalContext);
        }
    }

    pub(crate) fn attach_invocation(
        &mut self,
        entity: Entity,
        config: &McpConfig,
        name: String,
        arguments: Value,
    ) {
        let mut request = self.commands.entity(entity);
        request.insert((
            Name::new(name),
            JsonArguments(arguments),
            HostShell(config.shell.clone()),
            ToolInvocation,
            ToolCommandFallback,
        ));
        if let Some(anchor) = config.anchor {
            request.insert(ProcessAnchor(anchor));
        }
        if config.acp_session {
            request.insert(AcpSessionContext);
        }
        if config.acp_terminals {
            request.insert(AcpTerminalContext);
        }
    }

    pub(crate) fn parse_call_tool(arguments: &Value) -> Result<(String, Value), String> {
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
            return Err(format!(
                "meta-tool {name} must be invoked directly, not via {}",
                ToolDisclosureMode::CALL_TOOL
            ));
        }
        let target_arguments = match object.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(Value::Object(map)) => Value::Object(map.clone()),
            Some(_) => {
                return Err("vmux_call_tool field `arguments` must be a JSON object".to_string());
            }
        };
        Ok((name.to_string(), target_arguments))
    }
}

#[derive(Component, Clone)]
pub(crate) struct McpRuntime(pub(crate) tokio::runtime::Handle);

#[derive(Message)]
pub(crate) struct McpInput(pub(crate) Value);

#[derive(Message)]
pub(crate) struct McpOutput(pub(crate) Value);

impl McpInput {
    pub(crate) fn read(reader: &mut impl BufRead) -> io::Result<Option<Self>> {
        let mut line = String::new();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            return Ok(None);
        }
        let value = serde_json::from_str(line.trim_end())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Ok(Some(Self(value)))
    }
}

#[derive(Component)]
pub struct McpRequest {
    run_block_timeout: Duration,
    profile: Option<String>,
}

impl McpRequest {
    pub fn new(run_block_timeout: Duration) -> Self {
        Self {
            run_block_timeout,
            profile: None,
        }
    }

    pub fn with_profile(mut self, profile: Option<String>) -> Self {
        self.profile = profile;
        self
    }

    pub fn run_block_timeout(&self) -> Duration {
        self.run_block_timeout
    }

    pub fn profile(&self) -> Option<&str> {
        self.profile.as_deref()
    }
}

pub type McpFuture = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;

#[derive(Component)]
#[allow(unknown_lints, vmux_ecs_ownership)]
pub struct McpExecution(Mutex<Option<McpFuture>>);

impl McpExecution {
    pub fn new(future: impl Future<Output = Result<Value, String>> + Send + 'static) -> Self {
        Self(Mutex::new(Some(Box::pin(future))))
    }

    pub fn take(&mut self) -> Option<McpFuture> {
        self.0.get_mut().unwrap().take()
    }
}
