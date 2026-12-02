use std::future::Future;
use std::io::{self, BufRead};
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use serde_json::Value;
use vmux_api::protocol::ProcessId;
use vmux_ecs::{HostShell, JsonArguments, ProcessAnchor};
use vmux_tool::{
    AcpSessionContext, AcpTerminalContext, ToolCatalogRequest, ToolCommandFallback, ToolInvocation,
};

#[derive(Component, Clone)]
pub(crate) struct McpConfig {
    pub(crate) anchor: Option<ProcessId>,
    pub(crate) acp_session: bool,
    pub(crate) acp_terminals: bool,
    pub(crate) run_block_timeout: Duration,
    pub(crate) shell: String,
}

impl McpConfig {
    pub(crate) fn attach_catalog(&self, request: &mut EntityCommands<'_>) {
        request.insert((ToolCatalogRequest, HostShell(self.shell.clone())));
        if self.acp_session {
            request.insert(AcpSessionContext);
        }
        if self.acp_terminals {
            request.insert(AcpTerminalContext);
        }
    }

    pub(crate) fn attach_invocation(
        &self,
        request: &mut EntityCommands<'_>,
        name: String,
        arguments: Value,
    ) {
        request.insert((
            Name::new(name),
            JsonArguments(arguments),
            HostShell(self.shell.clone()),
            ToolInvocation,
            ToolCommandFallback,
        ));
        if let Some(anchor) = self.anchor {
            request.insert(ProcessAnchor(anchor));
        }
        if self.acp_session {
            request.insert(AcpSessionContext);
        }
        if self.acp_terminals {
            request.insert(AcpTerminalContext);
        }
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
