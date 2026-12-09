use std::future::Future;
use std::io::{self, BufRead, Read};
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
    pub(crate) profile: Option<String>,
    pub(crate) acp_session: bool,
    pub(crate) acp_terminals: bool,
    pub(crate) run_block_timeout: Duration,
    pub(crate) shell: String,
    pub(crate) external_only: bool,
    pub(crate) gateway: Option<vmux_tool::McpGatewayHandle>,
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

    pub(crate) fn dispatch_call(
        &mut self,
        entity: Entity,
        config: &McpConfig,
        name: String,
        arguments: Value,
    ) -> Result<(), String> {
        if vmux_tool::McpGateway::split_qualified_name(&name).is_some() {
            let Some(gateway) = config.gateway.clone() else {
                return Err(format!("external MCP gateway unavailable for tool: {name}"));
            };
            self.commands
                .entity(entity)
                .insert(McpExecution::new(async move {
                    tokio::task::spawn_blocking(move || gateway.call_tool(name, arguments))
                        .await
                        .map_err(|error| error.to_string())?
                }));
            return Ok(());
        }
        if config.external_only {
            return Err(format!(
                "built-in Vmux tools are disabled in external-only mode: {name}"
            ));
        }
        self.attach_invocation(entity, config, name, arguments);
        Ok(())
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
    const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

    pub(crate) fn read(reader: &mut impl BufRead) -> io::Result<Option<Self>> {
        let mut line = String::new();
        loop {
            line.clear();
            let read = reader
                .by_ref()
                .take(Self::MAX_MESSAGE_BYTES as u64 + 1)
                .read_line(&mut line)?;
            if read == 0 {
                return Ok(None);
            }
            if line.len() > Self::MAX_MESSAGE_BYTES {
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
            return Ok(Some(Self(value)));
        }
    }
}

#[derive(Component)]
pub struct McpRequest {
    pub run_block_timeout: Duration,
    pub profile: Option<String>,
}

impl McpRequest {
    pub fn new(run_block_timeout: Duration) -> Self {
        Self {
            run_block_timeout,
            profile: None,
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
pub(crate) struct McpTask(pub(crate) tokio::sync::oneshot::Receiver<Result<Value, String>>);

#[derive(Component)]
pub(crate) struct McpResult(pub(crate) Result<Value, String>);

#[derive(Component)]
pub(crate) struct McpProtocolError {
    pub(crate) code: i64,
    pub(crate) message: String,
}

pub type McpFuture = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;

#[derive(Component)]
#[allow(unknown_lints, vmux_ecs_ownership)]
pub struct McpExecution(pub Mutex<Option<McpFuture>>);

impl McpExecution {
    pub fn new(future: impl Future<Output = Result<Value, String>> + Send + 'static) -> Self {
        Self(Mutex::new(Some(Box::pin(future))))
    }
}

pub(crate) struct WakeGuard(pub(crate) vmux_ecs::cli::CliWake);

impl Drop for WakeGuard {
    fn drop(&mut self) {
        vmux_ecs::cli::CliWakeOps(&self.0).wake();
    }
}
