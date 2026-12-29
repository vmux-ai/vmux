use crossbeam_channel::{Sender, bounded, unbounded};
use serde_json::Value;

use super::{ExternalListOutcome, Gateway, McpGatewayError};

enum GatewayCommand {
    List {
        server_filter: Option<String>,
        reply: Sender<ExternalListOutcome>,
    },
    Describe {
        servers: Vec<String>,
        reply: Sender<ExternalListOutcome>,
    },
    Call {
        qualified_name: String,
        arguments: Value,
        reply: Sender<Result<Value, McpGatewayError>>,
    },
}

#[derive(Clone)]
pub struct GatewayHandle {
    sender: Sender<GatewayCommand>,
    _runtime: vmux_ecs::TokioRuntime,
}

impl GatewayHandle {
    #[cfg(test)]
    pub fn spawn(gateway: Gateway) -> Self {
        Self::spawn_with_runtime(gateway, vmux_ecs::TokioRuntime::new())
    }

    pub fn spawn_with_runtime(mut gateway: Gateway, runtime: vmux_ecs::TokioRuntime) -> Self {
        let (sender, receiver) = unbounded::<GatewayCommand>();
        let handle = runtime.handle.clone();
        gateway.attach_runtime(vmux_ecs::TokioRuntime::from_handle(handle.clone()));
        handle.spawn_blocking(move || {
            while let Ok(command) = receiver.recv() {
                match command {
                    GatewayCommand::List {
                        server_filter,
                        reply,
                    } => {
                        let _ = reply.send(gateway.list_tools(server_filter.as_deref()));
                    }
                    GatewayCommand::Describe { servers, reply } => {
                        let _ = reply.send(gateway.describe_servers(&servers));
                    }
                    GatewayCommand::Call {
                        qualified_name,
                        arguments,
                        reply,
                    } => {
                        let _ = reply.send(gateway.call_tool(&qualified_name, arguments));
                    }
                }
            }
        });
        Self {
            sender,
            _runtime: runtime,
        }
    }

    pub fn list_tools(&self, server_filter: Option<String>) -> ExternalListOutcome {
        let (reply, rx) = bounded(1);
        if self
            .sender
            .send(GatewayCommand::List {
                server_filter,
                reply,
            })
            .is_err()
        {
            return ExternalListOutcome::default();
        }
        rx.recv().unwrap_or_default()
    }

    pub fn call_tool(
        &self,
        qualified_name: String,
        arguments: Value,
    ) -> Result<Value, McpGatewayError> {
        let (reply, rx) = bounded(1);
        self.sender
            .send(GatewayCommand::Call {
                qualified_name,
                arguments,
                reply,
            })
            .map_err(|_| McpGatewayError::Stopped)?;
        rx.recv().map_err(|_| McpGatewayError::Closed)?
    }
}

impl From<(&GatewayHandle, Vec<String>)> for ExternalListOutcome {
    fn from((handle, servers): (&GatewayHandle, Vec<String>)) -> Self {
        let (reply, rx) = bounded(1);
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
