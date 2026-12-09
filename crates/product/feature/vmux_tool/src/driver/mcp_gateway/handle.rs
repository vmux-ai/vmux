use std::sync::OnceLock;

use crossbeam_channel::{Sender, bounded, unbounded};
use serde_json::Value;

use super::{ExternalListOutcome, McpGateway, McpGatewayMut};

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
}

impl McpGatewayHandle {
    pub fn spawn(gateway: McpGateway) -> Self {
        let (sender, receiver) = unbounded::<GatewayCommand>();
        let handle = match tokio::runtime::Handle::try_current() {
            Ok(handle) => handle,
            Err(_) => {
                static RUNTIME: OnceLock<vmux_ecs::TokioRuntime> = OnceLock::new();
                vmux_ecs::TokioRuntimeOps(RUNTIME.get_or_init(vmux_ecs::TokioRuntime::new))
                    .handle()
                    .clone()
            }
        };
        handle.spawn_blocking(move || {
            let mut gateway = gateway;
            while let Ok(command) = receiver.recv() {
                match command {
                    GatewayCommand::List {
                        server_filter,
                        reply,
                    } => {
                        let _ = reply
                            .send(McpGatewayMut(&mut gateway).list_tools(server_filter.as_deref()));
                    }
                    GatewayCommand::Describe { servers, reply } => {
                        let _ = reply.send(McpGatewayMut(&mut gateway).describe_servers(&servers));
                    }
                    GatewayCommand::Call {
                        qualified_name,
                        arguments,
                        reply,
                    } => {
                        let _ = reply.send(
                            McpGatewayMut(&mut gateway).call_tool(&qualified_name, arguments),
                        );
                    }
                }
            }
        });
        Self { sender }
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
