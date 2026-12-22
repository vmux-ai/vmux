use crossbeam_channel::{Sender, bounded, unbounded};
use serde_json::Value;

use super::{ExternalListOutcome, McpGateway};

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
        reply: Sender<Result<Value, String>>,
    },
}

#[derive(Clone)]
pub struct McpGatewayHandle {
    sender: Sender<GatewayCommand>,
    _runtime: vmux_ecs::TokioRuntime,
}

impl McpGatewayHandle {
    pub fn spawn(gateway: McpGateway) -> Self {
        Self::spawn_with_runtime(gateway, vmux_ecs::TokioRuntime::new())
    }

    pub fn spawn_with_runtime(mut gateway: McpGateway, runtime: vmux_ecs::TokioRuntime) -> Self {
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

    pub fn describe_servers(&self, servers: Vec<String>) -> ExternalListOutcome {
        let (reply, rx) = bounded(1);
        if self
            .sender
            .send(GatewayCommand::Describe { servers, reply })
            .is_err()
        {
            return ExternalListOutcome::default();
        }
        rx.recv().unwrap_or_default()
    }

    pub fn call_tool(&self, qualified_name: String, arguments: Value) -> Result<Value, String> {
        let (reply, rx) = bounded(1);
        self.sender
            .send(GatewayCommand::Call {
                qualified_name,
                arguments,
                reply,
            })
            .map_err(|_| "external MCP gateway stopped".to_string())?;
        rx.recv()
            .map_err(|_| "external MCP gateway closed before responding".to_string())?
    }
}
