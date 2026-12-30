use std::future::{Future, IntoFuture};
use std::pin::Pin;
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

pub(crate) struct BridgeCommand {
    pub(crate) profile: Option<String>,
    pub(crate) request: AgentRequest,
    pub(crate) anchor: Option<ProcessId>,
}

impl IntoFuture for BridgeCommand {
    type Output = Result<Value, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let socket = ServicePaths::from(self.profile.as_deref()).socket();
            let result = ServiceRpc::new(socket, BRIDGE_RPC_TIMEOUT)
                .command(self.request, self.anchor)
                .await
                .map_err(|error| error.to_string())?;
            Response::try_from(result)
                .map(|response| response.0)
                .map_err(|error| error.to_string())
        })
    }
}

pub(crate) struct BridgeQuery {
    pub(crate) profile: Option<String>,
    pub(crate) query: AgentRequest,
}

impl IntoFuture for BridgeQuery {
    type Output = Result<Value, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let socket = ServicePaths::from(self.profile.as_deref()).socket();
            let result = ServiceRpc::new(socket, BRIDGE_RPC_TIMEOUT)
                .query(self.query)
                .await
                .map_err(|error| error.to_string())?;
            Ok(Response::from(ServiceMessage::AgentQueryResult(result)).0)
        })
    }
}

pub(crate) struct MergedLiveCommands {
    pub(crate) profile: Option<String>,
    pub(crate) definitions: Vec<Definition>,
}

impl IntoFuture for MergedLiveCommands {
    type Output = Result<Vec<Definition>, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut definitions = self.definitions;
            let socket = ServicePaths::from(self.profile.as_deref()).socket();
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
        })
    }
}
