use bevy::prelude::*;
use vmux_api::protocol::{AgentCommandResult, AgentRequestId};
use vmux_ecs::agent::{
    AgentCommandResponse, AgentReply, AgentRequestAppExt, AgentRequestMessage,
    AgentRequestRouteSet, CommandOrigin,
};
use vmux_ecs::browser::{
    BrowserClickRequest, BrowserConsoleMessagesRequest, BrowserConsoleMessagesResponse,
    BrowserEvaluateRequest, BrowserEvaluateResponse, BrowserFillRequest, BrowserHoverRequest,
    BrowserInteractResponse, BrowserNavigationSnapshotResponse, BrowserNetworkRequestsRequest,
    BrowserNetworkRequestsResponse, BrowserPressKeyRequest, BrowserScrollRequest,
    BrowserScrollResponse, BrowserSelectRequest, BrowserSnapshotRequest, BrowserSnapshotResponse,
    BrowserWaitForRequest, BrowserWaitForResponse,
};
use vmux_ecs::event::HistoryOpenIntent;
use vmux_ecs::service::ServiceRequest;
use vmux_layout::active_pane::ActivatePane;
use vmux_layout::{
    BrowserGoBackRequest, BrowserGoForwardRequest, BrowserNavigateRequest, OpenBesideRequest,
    OpenInNewStackRequest,
};
use vmux_tool::{AgentWorkingDirectory, ToolQueryPlugin};

pub(crate) use crate::tool::{
    AgentBrowserClick, AgentBrowserConsoleMessages, AgentBrowserEvaluate, AgentBrowserFill,
    AgentBrowserGoBack, AgentBrowserGoForward, AgentBrowserHistorySearch, AgentBrowserHover,
    AgentBrowserNavigate, AgentBrowserNetworkRequests, AgentBrowserPressKey, AgentBrowserReadPage,
    AgentBrowserScroll, AgentBrowserSelect, AgentBrowserSnapshot, AgentBrowserWaitFor,
};

use super::agent_pane::AgentBrowserResolve;
use devtools::DevToolsQueriesPlugin;
pub(super) use open::BrowserOpenPlugin;
use queries::QueriesPlugin;

mod devtools;
mod open;
mod queries;
#[cfg(test)]
mod tests;

#[vmux_api::agent]
pub(crate) struct AgentOpenInNewStack {
    pub url: String,
}

pub(crate) struct AgentBrowserPlugin;

impl Plugin for AgentBrowserPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((BrowserOpenPlugin, QueriesPlugin, DevToolsQueriesPlugin))
            .add_agent_request::<AgentBrowserNavigate>()
            .add_agent_request::<AgentBrowserGoBack>()
            .add_agent_request::<AgentBrowserGoForward>()
            .add_agent_request::<AgentBrowserHistorySearch>()
            .add_agent_request::<AgentOpenInNewStack>()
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
            .add_message::<BrowserConsoleMessagesResponse>()
            .add_message::<BrowserNetworkRequestsRequest>()
            .add_message::<BrowserNetworkRequestsResponse>()
            .add_message::<BrowserEvaluateRequest>()
            .add_message::<BrowserEvaluateResponse>()
            .add_message::<BrowserNavigationSnapshotResponse>()
            .add_message::<ActivatePane>()
            .add_systems(Update, open_history)
            .add_systems(
                Update,
                ((
                    navigate,
                    go_back,
                    go_forward,
                    search_history,
                    open_in_new_stack,
                )
                    .after(AgentRequestRouteSet)
                    .before(crate::BrowserSystemSet::Navigate),)
                    .chain(),
            );
    }
}

fn open_history(
    mut intents: MessageReader<HistoryOpenIntent>,
    mut navigate: MessageWriter<AgentRequestMessage<AgentBrowserNavigate>>,
    mut open_in_new_stack: MessageWriter<AgentRequestMessage<AgentOpenInNewStack>>,
) {
    for intent in intents.read() {
        let reply = AgentReply::new(AgentRequestId::new());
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
    mut requests: MessageReader<AgentRequestMessage<AgentBrowserNavigate>>,
    mut navigate: MessageWriter<BrowserNavigateRequest>,
    mut open_beside: MessageWriter<OpenBesideRequest>,
    mut activate: MessageWriter<ActivatePane>,
    browse: AgentBrowserResolve,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        if !crate::page::attach::NavigationUrlPolicy(request.payload.url.trim()).is_allowed() {
            responses.write(request.reply.response(AgentCommandResult::Error(
                "browser_navigate: url scheme is not allowed".to_string(),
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
            if pane.is_some() {
                if browse.resolve_pane(&pane, &Some(*anchor)).is_none() {
                    responses.write(request.reply.response(AgentCommandResult::Error(
                        "browser_navigate: target pane is unavailable".to_string(),
                    )));
                    continue;
                }
            } else if let Some((claimed_pane, _, activation)) = browse.claim_browser_pane(*anchor) {
                profile = activation.profile.agent.clone();
                pane = Some(claimed_pane.to_bits().to_string());
                new_stack = true;
                activate.write(activation);
            } else if let Some(agent_pane) = browse.agent_pane(*anchor) {
                open_beside.write(OpenBesideRequest {
                    pane: agent_pane,
                    direction: None,
                    url: request.payload.url.clone(),
                    request_id: Some(request.reply.request_id.0),
                    focus: false,
                });
                continue;
            } else {
                responses.write(request.reply.response(AgentCommandResult::Error(
                    "browser_navigate: agent has no resolvable pane".to_string(),
                )));
                continue;
            }
        }
        navigate.write(BrowserNavigateRequest {
            url: request.payload.url.clone(),
            pane,
            request_id: Some(request.reply.request_id.0),
            new_stack,
            profile,
        });
    }
}

fn go_back(
    mut requests: MessageReader<AgentRequestMessage<AgentBrowserGoBack>>,
    mut go_back: MessageWriter<BrowserGoBackRequest>,
    mut activate: MessageWriter<ActivatePane>,
    browse: AgentBrowserResolve,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        let Some(resolved) = browse.command_pane(&request.payload.pane, &request.origin) else {
            responses.write(request.reply.response(AgentCommandResult::Error(
                "browser_go_back: target pane is unavailable".to_string(),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        go_back.write(BrowserGoBackRequest {
            pane: resolved.pane,
        });
        responses.write(request.reply.ok());
    }
}

fn go_forward(
    mut requests: MessageReader<AgentRequestMessage<AgentBrowserGoForward>>,
    mut go_forward: MessageWriter<BrowserGoForwardRequest>,
    mut activate: MessageWriter<ActivatePane>,
    browse: AgentBrowserResolve,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        let Some(resolved) = browse.command_pane(&request.payload.pane, &request.origin) else {
            responses.write(request.reply.response(AgentCommandResult::Error(
                "browser_go_forward: target pane is unavailable".to_string(),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        go_forward.write(BrowserGoForwardRequest {
            pane: resolved.pane,
        });
        responses.write(request.reply.ok());
    }
}

fn search_history(
    mut requests: MessageReader<AgentRequestMessage<AgentBrowserHistorySearch>>,
    urls: Query<
        (
            &vmux_ecs::PageMetadata,
            &vmux_ecs::VisitCount,
            &vmux_ecs::LastVisitedAt,
        ),
        With<vmux_ecs::Url>,
    >,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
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
                .unwrap_or(std::cmp::Ordering::Equal)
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
        responses.write(request.reply.response(AgentCommandResult::Text(body)));
    }
}

fn open_in_new_stack(
    mut requests: MessageReader<AgentRequestMessage<AgentOpenInNewStack>>,
    mut open: MessageWriter<OpenInNewStackRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        open.write(OpenInNewStackRequest {
            url: request.payload.url.clone(),
        });
        responses.write(request.reply.ok());
    }
}
