use serde_json::Value;
use vmux_api::protocol::{
    AgentListCommands, AgentRequest, AgentRequestId, ClientMessage, ProcessId, ServiceMessage,
};
use vmux_tool::ToolDefinition;
use vmux_transport::service::ServiceConnection;

use crate::protocol::McpResponse;

pub(crate) struct AgentBridge(pub(crate) Option<String>);

impl AgentBridge {
    pub(crate) async fn command(
        self,
        request: AgentRequest,
        anchor: Option<ProcessId>,
    ) -> Result<Value, String> {
        let request_id = AgentRequestId::new();
        let connection = ServiceConnection::connect_for_profile(self.0.as_deref())
            .await
            .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
        connection
            .send(&ClientMessage::AgentRequest {
                request_id,
                anchor,
                request,
            })
            .await
            .map_err(|error| format!("cannot send agent command: {error}"))?;

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err("timed out waiting for vmux_service response".to_string());
            }
            let Some(message) = tokio::time::timeout(remaining, connection.recv())
                .await
                .map_err(|_| "timed out waiting for vmux_service response".to_string())?
                .map_err(|error| format!("cannot read service response: {error}"))?
            else {
                return Err("vmux_service disconnected".to_string());
            };
            match message {
                ServiceMessage::AgentCommandResult {
                    request_id: received,
                    result,
                } if received == request_id => {
                    return McpResponse::command_result(result);
                }
                ServiceMessage::Error { message } => return Err(message),
                _ => {}
            }
        }
    }

    pub(crate) async fn query(self, query: AgentRequest) -> Result<Value, String> {
        let connection = ServiceConnection::connect_for_profile(self.0.as_deref())
            .await
            .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
        let response = Self::query_with(&connection, query).await?;
        Ok(McpResponse::query_response(response))
    }

    pub(crate) async fn query_with(
        connection: &ServiceConnection,
        query: AgentRequest,
    ) -> Result<ServiceMessage, String> {
        let request_id = AgentRequestId::new();
        connection
            .send(&ClientMessage::AgentQuery { request_id, query })
            .await
            .map_err(|error| format!("cannot send query: {error}"))?;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err("timed out waiting for vmux_service query response".to_string());
            }
            let Some(message) = tokio::time::timeout(remaining, connection.recv())
                .await
                .map_err(|_| "timed out waiting for vmux_service query response".to_string())?
                .map_err(|error| format!("cannot read query response: {error}"))?
            else {
                return Err("vmux_service disconnected".to_string());
            };
            if Self::response_request_id(&message) == Some(request_id) {
                return Ok(message);
            }
            if let ServiceMessage::Error { message } = message {
                return Err(message);
            }
        }
    }

    pub(crate) async fn merge_live_commands(
        self,
        mut definitions: Vec<ToolDefinition>,
    ) -> Result<Vec<ToolDefinition>, String> {
        if let Ok(connection) = ServiceConnection::connect_for_profile(self.0.as_deref()).await
            && let Ok(ServiceMessage::AgentQueryResult(result)) =
                Self::query_with(&connection, AgentRequest::encode(&AgentListCommands)?).await
            && !result.is_error
            && let Ok(commands) = serde_json::from_str(&result.content)
        {
            definitions = ToolDefinition::merge_commands(definitions, commands)?;
        }
        Ok(definitions)
    }

    fn response_request_id(message: &ServiceMessage) -> Option<AgentRequestId> {
        match message {
            ServiceMessage::AgentQueryResult(result) => Some(result.request_id),
            _ => None,
        }
    }
}
