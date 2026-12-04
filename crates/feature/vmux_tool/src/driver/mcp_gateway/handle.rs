use std::sync::mpsc;

use serde_json::Value;

use super::{ExternalListOutcome, McpGateway};

enum GatewayCommand {
    List {
        server_filter: Option<String>,
        reply: mpsc::Sender<ExternalListOutcome>,
    },
    Describe {
        servers: Vec<String>,
        reply: mpsc::Sender<ExternalListOutcome>,
    },
    Call {
        qualified_name: String,
        arguments: Value,
        reply: mpsc::Sender<Result<Value, String>>,
    },
}

#[derive(Clone)]
pub struct McpGatewayHandle {
    sender: mpsc::Sender<GatewayCommand>,
}

impl McpGatewayHandle {
    pub fn spawn(gateway: McpGateway) -> Self {
        let (sender, receiver) = mpsc::channel::<GatewayCommand>();
        let _ = std::thread::Builder::new()
            .name("vmux-mcp-gateway".into())
            .spawn(move || {
                let mut gateway = gateway;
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
        Self { sender }
    }

    pub fn list_tools(&self, server_filter: Option<String>) -> ExternalListOutcome {
        let (reply, rx) = mpsc::channel();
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
        let (reply, rx) = mpsc::channel();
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
        let (reply, rx) = mpsc::channel();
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
