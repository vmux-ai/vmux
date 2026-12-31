use std::sync::mpsc::{SyncSender, sync_channel};

use serde_json::Value;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use vmux_ecs::AsyncRuntime;

use super::{
    ExternalListOutcome, ExternalToolCall, Gateway, GatewayRuntimeAttached, McpGatewayError,
};

enum GatewayCommand {
    List {
        server_filter: Option<String>,
        reply: SyncSender<ExternalListOutcome>,
    },
    Describe {
        servers: Vec<String>,
        reply: SyncSender<ExternalListOutcome>,
    },
    Call {
        qualified_name: String,
        arguments: Value,
        reply: SyncSender<Result<Value, McpGatewayError>>,
    },
}

#[derive(Clone)]
pub struct GatewayHandle {
    sender: UnboundedSender<GatewayCommand>,
    _runtime: AsyncRuntime,
}

#[cfg(test)]
impl From<Gateway> for GatewayHandle {
    fn from(gateway: Gateway) -> Self {
        Self::from((gateway, AsyncRuntime::new()))
    }
}

impl From<(Gateway, AsyncRuntime)> for GatewayHandle {
    fn from((mut gateway, runtime): (Gateway, AsyncRuntime)) -> Self {
        let (sender, mut receiver) = unbounded_channel::<GatewayCommand>();
        let handle = runtime.handle.clone();
        let _ =
            GatewayRuntimeAttached::from((&mut gateway, AsyncRuntime::from_handle(handle.clone())));
        handle.spawn_blocking(move || {
            while let Some(command) = receiver.blocking_recv() {
                match command {
                    GatewayCommand::List {
                        server_filter,
                        reply,
                    } => {
                        let _ = reply.send(ExternalListOutcome::from((
                            &mut gateway,
                            server_filter.as_deref(),
                        )));
                    }
                    GatewayCommand::Describe { servers, reply } => {
                        let _ = reply.send(ExternalListOutcome::from((
                            &mut gateway,
                            servers.as_slice(),
                        )));
                    }
                    GatewayCommand::Call {
                        qualified_name,
                        arguments,
                        reply,
                    } => {
                        let _ = reply.send(
                            ExternalToolCall::try_from((
                                &mut gateway,
                                qualified_name.as_str(),
                                arguments,
                            ))
                            .map(|output| output.0),
                        );
                    }
                }
            }
        });
        Self {
            sender,
            _runtime: runtime,
        }
    }
}

impl From<(&GatewayHandle, Option<String>)> for ExternalListOutcome {
    fn from((handle, server_filter): (&GatewayHandle, Option<String>)) -> Self {
        let (reply, rx) = sync_channel(1);
        if handle
            .sender
            .send(GatewayCommand::List {
                server_filter,
                reply,
            })
            .is_err()
        {
            return Self::default();
        }
        rx.recv().unwrap_or_default()
    }
}

impl From<(&GatewayHandle, Vec<String>)> for ExternalListOutcome {
    fn from((handle, servers): (&GatewayHandle, Vec<String>)) -> Self {
        let (reply, rx) = sync_channel(1);
        if handle
            .sender
            .send(GatewayCommand::Describe { servers, reply })
            .is_err()
        {
            return Self::default();
        }
        rx.recv().unwrap_or_default()
    }
}

pub(crate) struct ExternalToolOutput(pub(crate) Value);

impl TryFrom<(&GatewayHandle, String, Value)> for ExternalToolOutput {
    type Error = McpGatewayError;

    fn try_from(
        (handle, qualified_name, arguments): (&GatewayHandle, String, Value),
    ) -> Result<Self, Self::Error> {
        let (reply, rx) = sync_channel(1);
        handle
            .sender
            .send(GatewayCommand::Call {
                qualified_name,
                arguments,
                reply,
            })
            .map_err(|_| McpGatewayError::Stopped)?;
        let value = rx.recv().map_err(|_| McpGatewayError::Closed)??;
        Ok(Self(value))
    }
}
