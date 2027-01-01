use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, AgentQueryResult, AgentRequestId, ClientMessage};
use vmux_api::target::TargetSpec;
use vmux_contract::browser::{
    BrowserConsoleMessagesRequest, BrowserInteractResponse, BrowserScrollResponse,
    BrowserSnapshotRequest, BrowserSnapshotResponse, BrowserWaitForRequest, BrowserWaitForResponse,
    ConsoleMessagesReply, NavigationSnapshotReply,
};
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::space::SpaceHierarchy;
use vmux_contract::layout::stack::Stack;
use vmux_contract::layout::tab::{Retiring, TabHierarchy};
use vmux_contract::layout::target::LayoutTargets;
use vmux_ecs::ProcessId;
use vmux_profile::{ProjectsRootError, ProjectsRootFilter, ProjectsRootQuery};
use vmux_tool::{AgentWorkingDirectory, QueryMessage};
use vmux_transport::ServiceRequest;

use super::super::agent_pane::{AgentBrowserPaneResolution, AgentBrowserTarget, AgentPaneSyncSet};
use super::{
    AgentBrowserConsoleMessages, AgentBrowserReadPage, AgentBrowserSnapshot, AgentBrowserWaitFor,
};
use crate::page_read::PageReadRequest;
use crate::targets::{BrowserTarget, BrowserTargetKind};

pub(super) struct QueriesPlugin;

impl Plugin for QueriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                (
                    route_snapshot,
                    route_page_read,
                    route_wait_for,
                    route_console_messages,
                )
                    .after(AgentPaneSyncSet)
                    .before(crate::BrowserSystemSet::Scroll),
                answer_working_directory.after(AgentPaneSyncSet),
                (
                    forward_snapshot_responses,
                    forward_scroll_responses,
                    forward_interact_responses,
                    forward_wait_for_responses,
                    forward_console_responses,
                    forward_snapshots,
                )
                    .after(crate::BrowserSystemSet::Snapshot),
            ),
        );
    }
}

fn route_snapshot(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserSnapshot>>,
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
                    Err("browser snapshot target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserSnapshotRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            webview: None,
        });
    }
}

fn route_page_read(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserReadPage>>,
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
                    Err("browser page read target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(PageReadRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            max_steps: request.payload.max_steps,
        });
    }
}

fn route_wait_for(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserWaitFor>>,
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
                    Err("browser wait_for target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserWaitForRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            text: request.payload.text.clone(),
            timeout_ms: request.payload.timeout_ms,
        });
    }
}

fn route_console_messages(
    mut queries: PopulatedMessageReader<QueryMessage<AgentBrowserConsoleMessages>>,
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
                    Err("browser console_messages target is unavailable".to_string()),
                )),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserConsoleMessagesRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            level: request.payload.level.clone(),
            clear: request.payload.clear,
        });
    }
}

fn answer_working_directory(
    mut requests: PopulatedMessageReader<QueryMessage<AgentWorkingDirectory>>,
    agents: Query<(&ProcessId, &AgentBrowserTarget)>,
    tabs: TabHierarchy,
    targets: LayoutTargets,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in requests.read() {
        let pane = if let Some(raw_target) = request
            .payload
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            TargetSpec::try_from(raw_target)
                .map_err(|error| error.to_string())
                .and_then(|spec| {
                    targets
                        .resolve(&spec, request.payload.anchor)
                        .map_err(String::from)
                })
                .and_then(|resolved| {
                    resolved
                        .pane
                        .ok_or_else(|| format!("target '{raw_target}' has no pane"))
                })
        } else if let Some(anchor) = request.payload.anchor {
            agents
                .iter()
                .find(|(pid, _)| **pid == anchor)
                .and_then(|(_, agent)| agent.agent_pane)
                .ok_or_else(|| "agent pane not found".to_string())
        } else {
            Err("agent pane not found".to_string())
        };
        let result = pane.and_then(|pane| {
            let startup_dir = tabs.startup_dir(pane).and_then(|raw| {
                let path = PathBuf::from(raw.trim());
                if !path.is_absolute() {
                    return None;
                }
                let canonical = path.canonicalize().ok()?;
                canonical.is_dir().then_some(canonical)
            });
            if let Some(path) = startup_dir {
                Ok(path.to_string_lossy().into_owned())
            } else {
                projects
                    .single()
                    .map_err(ProjectsRootError::from)
                    .and_then(<&Path>::try_from)
                    .map(|path| path.to_string_lossy().into_owned())
                    .map_err(|error| error.to_string())
            }
        });
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((request.request_id, result)),
        )));
    }
}

fn forward_snapshot_responses(
    mut responses: PopulatedMessageReader<BrowserSnapshotResponse>,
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

fn forward_scroll_responses(
    mut responses: PopulatedMessageReader<BrowserScrollResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let content = match &response.result {
            Ok(text) | Err(text) => text.clone(),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult {
                request_id: AgentRequestId(response.request_id),
                content,
                is_error: response.result.is_err(),
                image: None,
            },
        )));
    }
}

fn forward_interact_responses(
    mut responses: PopulatedMessageReader<BrowserInteractResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let content = match &response.result {
            Ok(text) | Err(text) => text.clone(),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult {
                request_id: AgentRequestId(response.request_id),
                content,
                is_error: response.result.is_err(),
                image: None,
            },
        )));
    }
}

fn forward_wait_for_responses(
    mut responses: PopulatedMessageReader<BrowserWaitForResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let content = match &response.result {
            Ok(text) | Err(text) => text.clone(),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult {
                request_id: AgentRequestId(response.request_id),
                content,
                is_error: response.result.is_err(),
                image: None,
            },
        )));
    }
}

fn forward_console_responses(
    mut responses: PopulatedMessageReader<ConsoleMessagesReply>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let content = match &response.result {
            Ok(text) | Err(text) => text.clone(),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult {
                request_id: AgentRequestId(response.request_id),
                content,
                is_error: response.result.is_err(),
                image: None,
            },
        )));
    }
}

fn forward_snapshots(
    mut responses: PopulatedMessageReader<NavigationSnapshotReply>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let result = match &response.result {
            Ok(json) => AgentCommandResult::Text(json.clone()),
            Err(message) => AgentCommandResult::Error(message.clone()),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentCommandResponse {
            request_id: AgentRequestId(response.request_id),
            result,
        }));
    }
}
