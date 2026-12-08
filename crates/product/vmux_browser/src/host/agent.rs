use bevy::prelude::*;
use vmux_api::protocol::{AgentCommandResult, AgentRequestId};
use vmux_ecs::agent::{
    AgentCommandResponse, AgentReply, AgentRequestAppExt, AgentRequestMessage,
    AgentRequestRouteSet, CommandOrigin,
};
use vmux_ecs::browser::{
    BrowserClickRequest, BrowserFillRequest, BrowserInteractResponse,
    BrowserNavigationSnapshotResponse, BrowserScrollRequest, BrowserScrollResponse,
    BrowserSnapshotRequest, BrowserSnapshotResponse,
};
use vmux_ecs::service::ServiceRequest;
use vmux_history::HistoryOpenIntent;
use vmux_layout::active_pane::ActivatePane;
use vmux_layout::{
    BrowserGoBackRequest, BrowserGoForwardRequest, BrowserNavigateRequest, OpenBesideRequest,
    OpenInNewStackRequest,
};
use vmux_tool::{AgentWorkingDirectory, ToolQueryAppExt};

use super::agent_pane::AgentBrowserResolve;
pub(super) use open::BrowserOpenPlugin;
use queries::QueriesPlugin;

mod open;
mod queries;
#[cfg(test)]
mod tests;

#[vmux_api::agent]
pub(crate) struct AgentBrowserNavigate {
    pub url: String,
    pub pane: Option<String>,
}

#[vmux_api::agent]
pub(crate) struct AgentBrowserGoBack {
    pub pane: Option<String>,
}

#[vmux_api::agent]
pub(crate) struct AgentBrowserGoForward {
    pub pane: Option<String>,
}

#[vmux_api::agent]
pub(crate) struct AgentBrowserHistorySearch {
    pub query: String,
    pub limit: u32,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserSnapshot {
    pub pane: Option<String>,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserReadPage {
    pub pane: Option<String>,
    pub max_steps: u8,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserScroll {
    pub pane: Option<String>,
    pub to: Option<String>,
    pub delta: Option<i32>,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserClick {
    pub pane: Option<String>,
    pub reference: u32,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserFill {
    pub pane: Option<String>,
    pub reference: u32,
    pub value: String,
    pub submit: bool,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent]
pub(crate) struct AgentOpenInNewStack {
    pub url: String,
}

pub(crate) struct AgentBrowserPlugin;

impl Plugin for AgentBrowserPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((BrowserOpenPlugin, QueriesPlugin))
            .add_agent_request::<AgentBrowserNavigate>()
            .add_agent_request::<AgentBrowserGoBack>()
            .add_agent_request::<AgentBrowserGoForward>()
            .add_agent_request::<AgentBrowserHistorySearch>()
            .add_agent_request::<AgentOpenInNewStack>()
            .add_tool_query::<AgentBrowserSnapshot>()
            .add_tool_query::<AgentBrowserReadPage>()
            .add_tool_query::<AgentBrowserScroll>()
            .add_tool_query::<AgentBrowserClick>()
            .add_tool_query::<AgentBrowserFill>()
            .add_tool_query::<AgentWorkingDirectory>()
            .add_message::<ServiceRequest>()
            .add_message::<BrowserSnapshotRequest>()
            .add_message::<crate::page_read::PageReadRequest>()
            .add_message::<BrowserSnapshotResponse>()
            .add_message::<BrowserScrollRequest>()
            .add_message::<BrowserScrollResponse>()
            .add_message::<BrowserClickRequest>()
            .add_message::<BrowserFillRequest>()
            .add_message::<BrowserInteractResponse>()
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
                    .after(AgentRequestRouteSet),)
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
            } else {
                profile = Some(format!("{anchor:?}"));
                if let Some(claim) = browse.claim_browser_pane(*anchor) {
                    pane = Some(claim.pane.to_bits().to_string());
                    new_stack = true;
                    activate.write(claim.activation);
                } else if let Some(agent_pane) = browse.agent_pane(*anchor) {
                    open_beside.write(OpenBesideRequest {
                        pane: agent_pane,
                        direction: None,
                        url: request.payload.url.clone(),
                        request_id: request.reply.request_id.0,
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
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        bevy::log::info!(
            "browser_history_search: query={:?} limit={}",
            request.payload.query,
            request.payload.limit
        );
        responses.write(request.reply.ok());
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
