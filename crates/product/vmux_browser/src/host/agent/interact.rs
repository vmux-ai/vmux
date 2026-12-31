use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentQueryResult, ClientMessage};
use vmux_contract::browser::{
    BrowserClickRequest, BrowserFillRequest, BrowserHoverRequest, BrowserPressKeyRequest,
    BrowserScrollRequest, BrowserSelectRequest,
};
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::space::SpaceHierarchy;
use vmux_contract::layout::stack::Stack;
use vmux_contract::layout::tab::Retiring;
use vmux_ecs::ProcessId;
use vmux_tool::QueryMessage;
use vmux_transport::ServiceRequest;

use super::super::agent_pane::{AgentBrowserPaneResolution, AgentBrowserTarget, AgentPaneSyncSet};
use super::{
    AgentBrowserClick, AgentBrowserFill, AgentBrowserHover, AgentBrowserPressKey,
    AgentBrowserScroll, AgentBrowserSelect,
};
use crate::targets::{BrowserTarget, BrowserTargetKind};

pub(super) struct InteractQueriesPlugin;

impl Plugin for InteractQueriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                route_scroll,
                route_click,
                route_fill,
                route_press_key,
                route_hover,
                route_select,
            )
                .after(AgentPaneSyncSet)
                .before(crate::BrowserSystemSet::Scroll),
        );
    }
}

fn route_scroll(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserScroll>>,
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
                    Err("browser scroll target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserScrollRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            to: request.payload.to.clone(),
            delta: request.payload.delta,
            reference: request.payload.reference,
        });
    }
}

fn route_click(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserClick>>,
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
                    Err("browser click target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserClickRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            reference: request.payload.reference,
        });
    }
}

fn route_fill(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserFill>>,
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
                    Err("browser fill target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserFillRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            reference: request.payload.reference,
            value: request.payload.value.clone(),
            submit: request.payload.submit,
        });
    }
}

fn route_press_key(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserPressKey>>,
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
                    Err("browser press_key target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserPressKeyRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            key: request.payload.key.clone(),
            reference: request.payload.reference,
        });
    }
}

fn route_hover(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserHover>>,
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
                    Err("browser hover target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserHoverRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            reference: request.payload.reference,
        });
    }
}

fn route_select(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserSelect>>,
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
                    Err("browser select target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserSelectRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            reference: request.payload.reference,
            value: request.payload.value.clone(),
        });
    }
}
