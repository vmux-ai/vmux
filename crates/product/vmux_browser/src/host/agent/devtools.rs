use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentQueryResult, AgentRequestId, ClientMessage};
use vmux_contract::browser::{
    BrowserEvaluateRequest, BrowserEvaluateResponse, BrowserNetworkRequestsRequest,
    NetworkRequestsReply,
};
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::space::SpaceHierarchy;
use vmux_contract::layout::stack::Stack;
use vmux_contract::layout::tab::Retiring;
use vmux_ecs::ProcessId;
use vmux_tool::QueryMessage;
use vmux_transport::ServiceRequest;

use super::super::agent_pane::{AgentBrowserPaneResolution, AgentBrowserTarget, AgentPaneSyncSet};
use super::{AgentBrowserEvaluate, AgentBrowserNetworkRequests};
use crate::targets::{BrowserTarget, BrowserTargetKind};

pub(super) struct DevToolsQueriesPlugin;

impl Plugin for DevToolsQueriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                (route_network_requests, route_evaluate)
                    .after(AgentPaneSyncSet)
                    .before(crate::BrowserSystemSet::Scroll),
                (forward_network_responses, forward_evaluate_responses)
                    .after(crate::BrowserSystemSet::Snapshot),
            ),
        );
    }
}

fn route_network_requests(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserNetworkRequests>>,
    agents: Query<(&ProcessId, &AgentBrowserTarget)>,
    nodes: Query<(Has<Pane>, Has<Stack>, Has<Retiring>)>,
    spaces: SpaceHierarchy,
    mut commands: Commands,
) {
    for request in queries.read() {
        let resolved =
            match (&request.payload.pane, request.payload.anchor) {
                (Some(pane), Some(anchor)) => agents
                    .iter()
                    .find(|(pid, _)| **pid == anchor)
                    .and_then(|(_, agent)| {
                        agent.agent_pane?;
                        let parsed = BrowserTarget::try_from(pane.as_str()).ok()?;
                        let (is_pane, is_stack, retiring) = nodes.get(parsed.entity).ok()?;
                        let valid = (parsed.kind == BrowserTargetKind::Pane && is_pane)
                            || (parsed.kind == BrowserTargetKind::Stack && is_stack && !retiring);
                        (valid && agent.agent_space == spaces.get(parsed.entity)).then(|| {
                            AgentBrowserPaneResolution {
                                pane: Some(pane.clone()),
                                activation: None,
                            }
                        })
                    }),
                (Some(pane), None) => Some(AgentBrowserPaneResolution {
                    pane: Some(pane.clone()),
                    activation: None,
                }),
                (None, Some(anchor)) => agents
                    .iter()
                    .find(|(pid, _)| **pid == anchor)
                    .and_then(|(_, agent)| agent.claimed_resolution.clone()),
                (None, None) => Some(AgentBrowserPaneResolution {
                    pane: None,
                    activation: None,
                }),
            };
        let Some(resolved) = resolved else {
            commands.write_message(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::from((
                    request.request_id,
                    Err("browser network_requests target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserNetworkRequestsRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            resource_type: request.payload.resource_type.clone(),
            failed_only: request.payload.failed_only,
            clear: request.payload.clear,
        });
    }
}

fn route_evaluate(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserEvaluate>>,
    agents: Query<(&ProcessId, &AgentBrowserTarget)>,
    nodes: Query<(Has<Pane>, Has<Stack>, Has<Retiring>)>,
    spaces: SpaceHierarchy,
    mut commands: Commands,
) {
    for request in queries.read() {
        let resolved =
            match (&request.payload.pane, request.payload.anchor) {
                (Some(pane), Some(anchor)) => agents
                    .iter()
                    .find(|(pid, _)| **pid == anchor)
                    .and_then(|(_, agent)| {
                        agent.agent_pane?;
                        let parsed = BrowserTarget::try_from(pane.as_str()).ok()?;
                        let (is_pane, is_stack, retiring) = nodes.get(parsed.entity).ok()?;
                        let valid = (parsed.kind == BrowserTargetKind::Pane && is_pane)
                            || (parsed.kind == BrowserTargetKind::Stack && is_stack && !retiring);
                        (valid && agent.agent_space == spaces.get(parsed.entity)).then(|| {
                            AgentBrowserPaneResolution {
                                pane: Some(pane.clone()),
                                activation: None,
                            }
                        })
                    }),
                (Some(pane), None) => Some(AgentBrowserPaneResolution {
                    pane: Some(pane.clone()),
                    activation: None,
                }),
                (None, Some(anchor)) => agents
                    .iter()
                    .find(|(pid, _)| **pid == anchor)
                    .and_then(|(_, agent)| agent.claimed_resolution.clone()),
                (None, None) => Some(AgentBrowserPaneResolution {
                    pane: None,
                    activation: None,
                }),
            };
        let Some(resolved) = resolved else {
            commands.write_message(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::from((
                    request.request_id,
                    Err("browser evaluate target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserEvaluateRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            expression: request.payload.expression.clone(),
        });
    }
}

fn forward_network_responses(
    mut responses: PopulatedMessageReader<NetworkRequestsReply>,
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
    mut responses: PopulatedMessageReader<BrowserEvaluateResponse>,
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
