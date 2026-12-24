use std::time::Duration;

use serde_json::Value;
use vmux_api::protocol::{
    AgentListCommands, AgentPayload, AgentRequest, ProcessId, ServiceMessage,
};
use vmux_tool::ToolDefinition;
use vmux_transport::service::{ServiceConnection, ServiceRpc};

use crate::protocol::McpResponse;

const BRIDGE_RPC_TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) struct AgentBridge(pub(crate) Option<String>);

impl AgentBridge {
    pub(crate) async fn command(
        self,
        request: AgentRequest,
        anchor: Option<ProcessId>,
    ) -> Result<Value, String> {
        let result = ServiceRpc::new(self.0, BRIDGE_RPC_TIMEOUT)
            .command(request, anchor)
            .await
            .map_err(|error| error.to_string())?;
        McpResponse::try_from(result)
            .map(|response| response.0)
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn query(self, query: AgentRequest) -> Result<Value, String> {
        let result = ServiceRpc::new(self.0, BRIDGE_RPC_TIMEOUT)
            .query(query)
            .await
            .map_err(|error| error.to_string())?;
        Ok(McpResponse::from(ServiceMessage::AgentQueryResult(result)).0)
    }

    pub(crate) async fn merge_live_commands(
        self,
        mut definitions: Vec<ToolDefinition>,
    ) -> Result<Vec<ToolDefinition>, String> {
        if let Ok(connection) = ServiceConnection::connect_for_profile(self.0.as_deref()).await
            && let Ok(result) = ServiceRpc::query_on(
                &connection,
                AgentRequest::try_from(AgentPayload(&AgentListCommands))?,
                BRIDGE_RPC_TIMEOUT,
            )
            .await
            && !result.is_error
            && let Ok(commands) = serde_json::from_str(&result.content)
        {
            definitions = ToolDefinition::merge_commands(definitions, commands)
                .map_err(|error| error.to_string())?;
        }
        Ok(definitions)
    }
}
