use bevy::prelude::*;
use vmux_api::protocol::{AgentCommandResult, AgentQueryResult, AgentRequestId, ClientMessage};
use vmux_ecs::browser::{
    BrowserClickRequest, BrowserConsoleMessagesRequest, BrowserFillRequest, BrowserHoverRequest,
    BrowserInteractResponse, BrowserPressKeyRequest, BrowserScrollRequest, BrowserScrollResponse,
    BrowserSelectRequest, BrowserSnapshotRequest, BrowserSnapshotResponse, BrowserWaitForRequest,
    BrowserWaitForResponse, ConsoleMessagesReply, NavigationSnapshotReply,
};
use vmux_ecs::layout::{stack::ActivatePane, target::LayoutTargets};
use vmux_profile::{ProjectsRootFilter, ProjectsRootQuery};
use vmux_tool::{AgentWorkingDirectory, ToolQueryMessage};
use vmux_transport::ServiceRequest;

use super::super::agent_pane::AgentBrowserResolve;
use super::{
    AgentBrowserClick, AgentBrowserConsoleMessages, AgentBrowserFill, AgentBrowserHover,
    AgentBrowserPressKey, AgentBrowserReadPage, AgentBrowserScroll, AgentBrowserSelect,
    AgentBrowserSnapshot, AgentBrowserWaitFor,
};

pub(super) struct QueriesPlugin;

impl Plugin for QueriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                (
                    route_snapshot,
                    route_page_read,
                    route_scroll,
                    route_click,
                    route_fill,
                    route_press_key,
                    route_hover,
                    route_select,
                    route_wait_for,
                    route_console_messages,
                )
                    .before(crate::BrowserSystemSet::Scroll),
                answer_working_directory,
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
    mut queries: PopulatedMessageReader<ToolQueryMessage<AgentBrowserSnapshot>>,
    mut snapshots: MessageWriter<BrowserSnapshotRequest>,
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
                    Err("browser snapshot target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(request) = resolved.activation {
            activate.write(request);
        }
        snapshots.write(BrowserSnapshotRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            webview: None,
        });
    }
}

fn route_page_read(
    mut queries: PopulatedMessageReader<ToolQueryMessage<AgentBrowserReadPage>>,
    mut page_reads: MessageWriter<crate::page_read::PageReadRequest>,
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
                    Err("browser page read target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        page_reads.write(crate::page_read::PageReadRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            max_steps: request.payload.max_steps,
        });
    }
}

fn route_scroll(
    mut queries: PopulatedMessageReader<ToolQueryMessage<AgentBrowserScroll>>,
    mut scrolls: MessageWriter<BrowserScrollRequest>,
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
                    Err("browser scroll target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(request) = resolved.activation {
            activate.write(request);
        }
        scrolls.write(BrowserScrollRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            to: request.payload.to.clone(),
            delta: request.payload.delta,
            reference: request.payload.reference,
        });
    }
}

fn route_click(
    mut queries: PopulatedMessageReader<ToolQueryMessage<AgentBrowserClick>>,
    mut clicks: MessageWriter<BrowserClickRequest>,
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
                    Err("browser click target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        clicks.write(BrowserClickRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            reference: request.payload.reference,
        });
    }
}

fn route_fill(
    mut queries: PopulatedMessageReader<ToolQueryMessage<AgentBrowserFill>>,
    mut fills: MessageWriter<BrowserFillRequest>,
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
                    Err("browser fill target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        fills.write(BrowserFillRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            reference: request.payload.reference,
            value: request.payload.value.clone(),
            submit: request.payload.submit,
        });
    }
}

fn route_press_key(
    mut queries: PopulatedMessageReader<ToolQueryMessage<AgentBrowserPressKey>>,
    mut press_keys: MessageWriter<BrowserPressKeyRequest>,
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
                    Err("browser press_key target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        press_keys.write(BrowserPressKeyRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            key: request.payload.key.clone(),
            reference: request.payload.reference,
        });
    }
}

fn route_hover(
    mut queries: PopulatedMessageReader<ToolQueryMessage<AgentBrowserHover>>,
    mut hovers: MessageWriter<BrowserHoverRequest>,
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
                    Err("browser hover target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        hovers.write(BrowserHoverRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            reference: request.payload.reference,
        });
    }
}

fn route_select(
    mut queries: PopulatedMessageReader<ToolQueryMessage<AgentBrowserSelect>>,
    mut selects: MessageWriter<BrowserSelectRequest>,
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
                    Err("browser select target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        selects.write(BrowserSelectRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            reference: request.payload.reference,
            value: request.payload.value.clone(),
        });
    }
}

fn route_wait_for(
    mut queries: PopulatedMessageReader<ToolQueryMessage<AgentBrowserWaitFor>>,
    mut waits: MessageWriter<BrowserWaitForRequest>,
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
                    Err("browser wait_for target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        waits.write(BrowserWaitForRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            text: request.payload.text.clone(),
            timeout_ms: request.payload.timeout_ms,
        });
    }
}

fn route_console_messages(
    mut queries: PopulatedMessageReader<ToolQueryMessage<AgentBrowserConsoleMessages>>,
    mut console: MessageWriter<BrowserConsoleMessagesRequest>,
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
                    Err("browser console_messages target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        if let Some(activation) = resolved.activation {
            activate.write(activation);
        }
        console.write(BrowserConsoleMessagesRequest {
            request_id: request.request_id.0,
            pane: resolved.pane,
            level: request.payload.level.clone(),
            clear: request.payload.clear,
        });
    }
}

fn answer_working_directory(
    mut requests: PopulatedMessageReader<ToolQueryMessage<AgentWorkingDirectory>>,
    browse: AgentBrowserResolve,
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
            vmux_api::target::TargetSpec::parse(raw_target)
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
            browse
                .agent_pane(anchor)
                .ok_or_else(|| "agent pane not found".to_string())
        } else {
            Err("agent pane not found".to_string())
        };
        let result = pane.and_then(|pane| {
            if let Some(path) = browse.working_directory_for_pane(pane) {
                Ok(path.to_string_lossy().into_owned())
            } else {
                projects
                    .single()
                    .map_err(vmux_profile::ProjectsRootError::from)
                    .and_then(|item| item.path())
                    .map(|path| path.to_string_lossy().into_owned())
                    .map_err(|error| error.to_string())
            }
        });
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(request.request_id, result),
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

fn forward_interact_responses(
    mut responses: PopulatedMessageReader<BrowserInteractResponse>,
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

fn forward_wait_for_responses(
    mut responses: PopulatedMessageReader<BrowserWaitForResponse>,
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

fn forward_console_responses(
    mut responses: PopulatedMessageReader<ConsoleMessagesReply>,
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
