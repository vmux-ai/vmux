use std::cmp::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, AgentRequestId};
use vmux_contract::agent::{
    AgentCommandResponse, AgentReply, AgentRequestMessage, AgentRequestRoutePlugin,
    AgentRequestRouteSet, CommandOrigin,
};
use vmux_contract::browser::{
    BrowserClickRequest, BrowserConsoleMessagesRequest, BrowserEvaluateRequest,
    BrowserEvaluateResponse, BrowserFillRequest, BrowserHoverRequest, BrowserInteractResponse,
    BrowserNetworkRequestsRequest, BrowserPressKeyRequest, BrowserScrollRequest,
    BrowserScrollResponse, BrowserSelectRequest, BrowserSnapshotRequest, BrowserSnapshotResponse,
    BrowserWaitForRequest, BrowserWaitForResponse, ConsoleMessagesReply, NavigationSnapshotReply,
    NetworkRequestsReply,
};
use vmux_contract::event::HistoryOpenIntent;
use vmux_contract::layout::pane::{OpenBesideRequest, Pane};
use vmux_contract::layout::space::SpaceHierarchy;
use vmux_contract::layout::stack::{ActivatePane, Stack};
use vmux_contract::layout::tab::Retiring;
use vmux_contract::layout::{
    BrowserGoBackRequest, BrowserGoForwardRequest, BrowserNavigateRequest, OpenInNewStackRequest,
};
use vmux_ecs::ProcessId;
use vmux_tool::{AgentWorkingDirectory, ToolQueryPlugin};
use vmux_transport::ServiceRequest;

pub(crate) use crate::tool::{
    AgentBrowserClick, AgentBrowserConsoleMessages, AgentBrowserEvaluate, AgentBrowserFill,
    AgentBrowserGoBack, AgentBrowserGoForward, AgentBrowserHistorySearch, AgentBrowserHover,
    AgentBrowserNavigate, AgentBrowserNetworkRequests, AgentBrowserPressKey, AgentBrowserReadPage,
    AgentBrowserScroll, AgentBrowserSelect, AgentBrowserSnapshot, AgentBrowserWaitFor,
};

use super::agent_pane::{
    AgentBrowserPaneResolution, AgentBrowserTarget, AgentPaneSyncPlugin, AgentPaneSyncSet,
};
use crate::page::attach::NavigationUrlPolicy;
use crate::targets::{BrowserTarget, BrowserTargetKind};
use devtools::DevToolsQueriesPlugin;
use interact::InteractQueriesPlugin;
pub(super) use open::BrowserOpenPlugin;
use queries::QueriesPlugin;

mod devtools;
mod interact;
mod open;
mod queries;
#[cfg(test)]
mod tests;

#[vmux_api::agent]
pub(crate) struct AgentOpenInNewStack {
    pub url: String,
}

pub(crate) struct AgentBrowserPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AgentBrowserStep {
    Navigate,
    Open,
}

impl Plugin for AgentBrowserPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AgentPaneSyncPlugin,
            BrowserOpenPlugin,
            QueriesPlugin,
            InteractQueriesPlugin,
            DevToolsQueriesPlugin,
            AgentRequestRoutePlugin::<AgentBrowserNavigate>::default(),
            AgentRequestRoutePlugin::<AgentBrowserGoBack>::default(),
            AgentRequestRoutePlugin::<AgentBrowserGoForward>::default(),
            AgentRequestRoutePlugin::<AgentBrowserHistorySearch>::default(),
            AgentRequestRoutePlugin::<AgentOpenInNewStack>::default(),
        ))
        .add_plugins((
            ToolQueryPlugin::<AgentBrowserSnapshot>::default(),
            ToolQueryPlugin::<AgentBrowserReadPage>::default(),
            ToolQueryPlugin::<AgentBrowserScroll>::default(),
            ToolQueryPlugin::<AgentBrowserClick>::default(),
            ToolQueryPlugin::<AgentBrowserFill>::default(),
            ToolQueryPlugin::<AgentBrowserPressKey>::default(),
            ToolQueryPlugin::<AgentBrowserHover>::default(),
            ToolQueryPlugin::<AgentBrowserSelect>::default(),
            ToolQueryPlugin::<AgentBrowserWaitFor>::default(),
            ToolQueryPlugin::<AgentBrowserConsoleMessages>::default(),
            ToolQueryPlugin::<AgentBrowserNetworkRequests>::default(),
            ToolQueryPlugin::<AgentBrowserEvaluate>::default(),
            ToolQueryPlugin::<AgentWorkingDirectory>::default(),
        ))
        .add_message::<ServiceRequest>()
        .add_message::<BrowserSnapshotRequest>()
        .add_message::<crate::page_read::PageReadRequest>()
        .add_message::<BrowserSnapshotResponse>()
        .add_message::<BrowserScrollRequest>()
        .add_message::<BrowserScrollResponse>()
        .add_message::<BrowserClickRequest>()
        .add_message::<BrowserFillRequest>()
        .add_message::<BrowserPressKeyRequest>()
        .add_message::<BrowserHoverRequest>()
        .add_message::<BrowserSelectRequest>()
        .add_message::<BrowserInteractResponse>()
        .add_message::<BrowserWaitForRequest>()
        .add_message::<BrowserWaitForResponse>()
        .add_message::<BrowserConsoleMessagesRequest>()
        .add_message::<ConsoleMessagesReply>()
        .add_message::<BrowserNetworkRequestsRequest>()
        .add_message::<NetworkRequestsReply>()
        .add_message::<BrowserEvaluateRequest>()
        .add_message::<BrowserEvaluateResponse>()
        .add_message::<NavigationSnapshotReply>()
        .add_message::<ActivatePane>()
        .configure_sets(
            Update,
            (AgentBrowserStep::Navigate, AgentBrowserStep::Open)
                .chain()
                .after(AgentPaneSyncSet)
                .after(AgentRequestRouteSet)
                .before(crate::BrowserSystemSet::Navigate),
        )
        .add_systems(Update, open_history)
        .add_systems(
            Update,
            (
                (navigate, go_back, go_forward)
                    .chain()
                    .in_set(AgentBrowserStep::Navigate),
                (search_history, open_in_new_stack)
                    .chain()
                    .in_set(AgentBrowserStep::Open),
            ),
        );
    }
}

fn open_history(
    mut intents: PopulatedMessageReader<HistoryOpenIntent>,
    mut navigate: MessageWriter<AgentRequestMessage<AgentBrowserNavigate>>,
    mut open_in_new_stack: MessageWriter<AgentRequestMessage<AgentOpenInNewStack>>,
) {
    for intent in intents.read() {
        let reply = AgentReply {
            request_id: AgentRequestId::default(),
        };
        if intent.in_new_stack {
            open_in_new_stack.write(AgentRequestMessage {
                reply,
                origin: CommandOrigin::User,
                payload: AgentOpenInNewStack {
                    url: intent.url.clone(),
                },
            });
        } else {
            navigate.write(AgentRequestMessage {
                reply,
                origin: CommandOrigin::User,
                payload: AgentBrowserNavigate {
                    url: intent.url.clone(),
                    pane: None,
                },
            });
        }
    }
}

fn navigate(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentBrowserNavigate>>,
    agents: Query<(&ProcessId, &AgentBrowserTarget)>,
    nodes: Query<(Has<Pane>, Has<Stack>, Has<Retiring>)>,
    spaces: SpaceHierarchy,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !bool::from(NavigationUrlPolicy(request.payload.url.trim())) {
            commands.write_message(AgentCommandResponse::from((
                request.reply,
                AgentCommandResult::Error(
                    "browser_navigate: url scheme is not allowed".to_string(),
                ),
            )));
            continue;
        }
        let mut pane = request.payload.pane.clone();
        let mut new_stack = false;
        let mut profile = None;
        if let CommandOrigin::Agent {
            anchor: Some(anchor),
            ..
        } = &request.origin
        {
            let agent = agents
                .iter()
                .find(|(pid, _)| **pid == *anchor)
                .map(|(_, target)| target);
            if let Some(raw_pane) = pane.as_deref() {
                let valid = agent.is_some_and(|agent| {
                    agent.agent_pane.is_some()
                        && BrowserTarget::try_from(raw_pane).is_ok_and(|parsed| {
                            let Ok((is_pane, is_stack, retiring)) = nodes.get(parsed.entity) else {
                                return false;
                            };
                            let kind_ok = (parsed.kind == BrowserTargetKind::Pane && is_pane)
                                || (parsed.kind == BrowserTargetKind::Stack
                                    && is_stack
                                    && !retiring);
                            kind_ok && agent.agent_space == spaces.get(parsed.entity)
                        })
                });
                if !valid {
                    commands.write_message(AgentCommandResponse::from((
                        request.reply,
                        AgentCommandResult::Error(
                            "browser_navigate: target pane is unavailable".to_string(),
                        ),
                    )));
                    continue;
                }
            } else if let Some((claimed_pane, activation)) =
                agent.and_then(|agent| agent.claimed_pane.zip(agent.activation.clone()))
            {
                profile = activation.profile.agent.clone();
                pane = Some(claimed_pane.to_bits().to_string());
                new_stack = true;
                commands.write_message(activation);
            } else if let Some(agent_pane) = agent.and_then(|agent| agent.agent_pane) {
                commands.write_message(OpenBesideRequest {
                    pane: agent_pane,
                    direction: None,
                    url: request.payload.url.clone(),
                    request_id: Some(request.reply.request_id.0),
                    focus: false,
                });
                continue;
            } else {
                commands.write_message(AgentCommandResponse::from((
                    request.reply,
                    AgentCommandResult::Error(
                        "browser_navigate: agent has no resolvable pane".to_string(),
                    ),
                )));
                continue;
            }
        }
        commands.write_message(BrowserNavigateRequest {
            url: request.payload.url.clone(),
            pane,
            request_id: Some(request.reply.request_id.0),
            new_stack,
            profile,
        });
    }
}

fn go_back(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentBrowserGoBack>>,
    agents: Query<(&ProcessId, &AgentBrowserTarget)>,
    nodes: Query<(Has<Pane>, Has<Stack>, Has<Retiring>)>,
    spaces: SpaceHierarchy,
    mut commands: Commands,
) {
    for request in requests.read() {
        let anchor = match &request.origin {
            CommandOrigin::Agent { anchor, .. } => *anchor,
            _ => None,
        };
        let resolved =
            match (&request.payload.pane, anchor) {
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
            commands.write_message(AgentCommandResponse::from((
                request.reply,
                AgentCommandResult::Error(
                    "browser_go_back: target pane is unavailable".to_string(),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserGoBackRequest {
            pane: resolved.pane,
        });
        commands.write_message(AgentCommandResponse::from(request.reply));
    }
}

fn go_forward(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentBrowserGoForward>>,
    agents: Query<(&ProcessId, &AgentBrowserTarget)>,
    nodes: Query<(Has<Pane>, Has<Stack>, Has<Retiring>)>,
    spaces: SpaceHierarchy,
    mut commands: Commands,
) {
    for request in requests.read() {
        let anchor = match &request.origin {
            CommandOrigin::Agent { anchor, .. } => *anchor,
            _ => None,
        };
        let resolved =
            match (&request.payload.pane, anchor) {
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
            commands.write_message(AgentCommandResponse::from((
                request.reply,
                AgentCommandResult::Error(
                    "browser_go_forward: target pane is unavailable".to_string(),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            commands.write_message(activation);
        }
        commands.write_message(BrowserGoForwardRequest {
            pane: resolved.pane,
        });
        commands.write_message(AgentCommandResponse::from(request.reply));
    }
}

fn search_history(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentBrowserHistorySearch>>,
    urls: Query<
        (
            &vmux_ecs::PageMetadata,
            &vmux_contract::VisitCount,
            &vmux_ecs::LastVisitedAt,
        ),
        With<vmux_contract::Url>,
    >,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as i64);
    for request in requests.read() {
        let query = request.payload.query.trim().to_lowercase();
        let limit = (request.payload.limit as usize).clamp(1, 200);
        let mut scored = Vec::new();
        for (metadata, count, last) in &urls {
            let strength = if query.is_empty() {
                1.0f32
            } else {
                let url_lower = metadata.url.to_lowercase();
                let title_lower = metadata.title.to_lowercase();
                let mut value = 0.0f32;
                if url_lower.starts_with(&query) {
                    value += 3.0;
                } else if url_lower.contains(&query) {
                    value += 1.0;
                }
                if title_lower.starts_with(&query) {
                    value += 2.0;
                } else if title_lower.contains(&query) {
                    value += 1.0;
                }
                value
            };
            if strength == 0.0 {
                continue;
            }
            let age_hours = ((now - last.0).max(0) as f32) / 3_600_000.0;
            let decay = 1.0 / (1.0 + age_hours / 24.0);
            let score = count.0 as f32 * decay * strength;
            scored.push((score, last.0, metadata, count.0));
        }
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(Ordering::Equal)
                .then_with(|| b.1.cmp(&a.1))
        });
        scored.truncate(limit);
        let entries: Vec<_> = scored
            .into_iter()
            .map(|(_, last, metadata, visit_count)| {
                serde_json::json!({
                    "url": metadata.url,
                    "title": metadata.title,
                    "visit_count": visit_count,
                    "last_visited_at": last,
                })
            })
            .collect();
        let body = serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string());
        responses.write(AgentCommandResponse::from((
            request.reply,
            AgentCommandResult::Text(body),
        )));
    }
}

fn open_in_new_stack(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentOpenInNewStack>>,
    mut open: MessageWriter<OpenInNewStackRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        open.write(OpenInNewStackRequest {
            url: request.payload.url.clone(),
        });
        responses.write(AgentCommandResponse::from(request.reply));
    }
}
