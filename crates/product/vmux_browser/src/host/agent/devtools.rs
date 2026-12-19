use bevy::prelude::*;
use vmux_api::protocol::{AgentQueryResult, AgentRequestId, ClientMessage};
use vmux_ecs::browser::{
    BrowserEvaluateRequest, BrowserEvaluateResponse, BrowserNetworkRequestsRequest,
    BrowserNetworkRequestsResponse,
};
use vmux_ecs::service::ServiceRequest;
use vmux_layout::active_pane::ActivatePane;
use vmux_tool::{ToolQueryMessage, ToolQueryRouteSet};

use super::super::agent_pane::AgentBrowserResolve;
use super::{AgentBrowserEvaluate, AgentBrowserNetworkRequests};

pub(super) struct DevToolsQueriesPlugin;

impl Plugin for DevToolsQueriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (route_network_requests, route_evaluate)
                    .after(ToolQueryRouteSet)
                    .before(crate::BrowserSystemSet::Scroll),
                (forward_network_responses, forward_evaluate_responses)
                    .after(crate::BrowserSystemSet::Snapshot),
            ),
        );
    }
}

fn route_network_requests(
    mut queries: MessageReader<ToolQueryMessage<AgentBrowserNetworkRequests>>,
    mut network_requests: MessageWriter<BrowserNetworkRequestsRequest>,
    mut activate: MessageWriter<ActivatePane>,
    browse: AgentBrowserResolve,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in queries.read() {
        let Some(resolved) = browse.resolve_pane(&request.payload.pane, &request.payload.anchor)
        else {
            service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::text(
                    request.request_id,
                    Err("browser network_requests target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        network_requests.write(BrowserNetworkRequestsRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            resource_type: request.payload.resource_type.clone(),
            failed_only: request.payload.failed_only,
            clear: request.payload.clear,
        });
    }
}

fn route_evaluate(
    mut queries: MessageReader<ToolQueryMessage<AgentBrowserEvaluate>>,
    mut evaluates: MessageWriter<BrowserEvaluateRequest>,
    mut activate: MessageWriter<ActivatePane>,
    browse: AgentBrowserResolve,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in queries.read() {
        let Some(resolved) = browse.resolve_pane(&request.payload.pane, &request.payload.anchor)
        else {
            service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::text(
                    request.request_id,
                    Err("browser evaluate target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        evaluates.write(BrowserEvaluateRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            expression: request.payload.expression.clone(),
        });
    }
}

fn forward_network_responses(
    mut responses: MessageReader<BrowserNetworkRequestsResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let (content, is_error) = match &response.result {
            Ok(content) => (content.clone(), false),
            Err(message) => (message.clone(), true),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult {
                request_id: AgentRequestId(response.request_id),
                content,
                is_error,
                image: None,
            },
        )));
    }
}

fn forward_evaluate_responses(
    mut responses: MessageReader<BrowserEvaluateResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let (content, is_error) = match &response.result {
            Ok(content) => (content.clone(), false),
            Err(message) => (message.clone(), true),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult {
                request_id: AgentRequestId(response.request_id),
                content,
                is_error,
                image: None,
            },
        )));
    }
}
