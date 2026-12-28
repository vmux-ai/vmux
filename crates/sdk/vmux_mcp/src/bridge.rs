use std::time::Duration;

use serde_json::Value;
use vmux_api::protocol::{
    AgentListCommands, AgentPayload, AgentRequest, ProcessId, ServiceMessage,
};
use vmux_profile::ServicePaths;
use vmux_tool::Definition;
use vmux_transport::service::{ServiceConnection, ServiceRpc};

use crate::protocol::Response;

const BRIDGE_RPC_TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) struct AgentBridge(pub(crate) Option<String>);

impl AgentBridge {
    pub(crate) async fn command(
        self,
        request: AgentRequest,
        anchor: Option<ProcessId>,
    ) -> Result<Value, String> {
        let socket = ServicePaths::from(self.0.as_deref()).socket();
        let result = ServiceRpc::new(socket, BRIDGE_RPC_TIMEOUT)
            .command(request, anchor)
            .await
            .map_err(|error| error.to_string())?;
        Response::try_from(result)
            .map(|response| response.0)
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn query(self, query: AgentRequest) -> Result<Value, String> {
        let socket = ServicePaths::from(self.0.as_deref()).socket();
        let result = ServiceRpc::new(socket, BRIDGE_RPC_TIMEOUT)
            .query(query)
            .await
            .map_err(|error| error.to_string())?;
        Ok(Response::from(ServiceMessage::AgentQueryResult(result)).0)
    }

    pub(crate) async fn merge_live_commands(
        self,
        mut definitions: Vec<Definition>,
    ) -> Result<Vec<Definition>, String> {
        let socket = ServicePaths::from(self.0.as_deref()).socket();
        if let Ok(connection) = ServiceConnection::connect(&socket).await
            && let Ok(result) = ServiceRpc::query_on(
                &connection,
                AgentRequest::try_from(AgentPayload(&AgentListCommands))?,
                BRIDGE_RPC_TIMEOUT,
            )
            .await
            && !result.is_error
            && let Ok(commands) = serde_json::from_str(&result.content)
        {
            definitions = Definition::merge_commands(definitions, commands)
                .map_err(|error| error.to_string())?;
        }
        Ok(definitions)
    }
}
