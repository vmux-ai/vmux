use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use vmux_api::BinEvent;
use vmux_api::protocol::{
    AgentCommandResult, AgentPayload, AgentQueryResult, AgentRequest, AgentRequestId,
    AgentResolveTarget, ClientMessage, ResolvedTarget, layout,
};
use vmux_api::target::TargetSpec;
use vmux_contract::{AgentOpenBeside, AgentPaneDirection};
use vmux_ecs::cli::{CliInvocation, CliToolSet};
use vmux_ecs::{ProcessAnchor, ToolCallSet, ToolQuerySet};
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{
    AddedTool, CliResponder, ToolCommand, ToolCommandFallback, ToolInputPlugin, ToolQuery,
    ToolQueryHandled, ToolQueryRequest,
};
use vmux_transport::{ServiceMessageSet, ServiceRequest};

use super::agent::{AgentReadLayout, AgentSelectTab, AgentUpdateLayout};
use crate::apply::{LayoutApplyResponse, LayoutSnapshotRequest, LayoutSnapshotResponse};
use crate::cli_commands::{AgentLayoutOpenPage, AgentLayoutRead, AgentLayoutSelectTab};
use crate::target::LayoutTargets;

pub struct LayoutToolPlugin;

impl Plugin for LayoutToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            ToolInputPlugin::<OpenPageTool>::default(),
            ToolInputPlugin::<ReadLayoutTool>::default(),
            ToolInputPlugin::<SelectTabTool>::default(),
            ToolInputPlugin::<UpdateLayoutTool>::default(),
        ))
        .add_message::<ToolQueryRequest>()
        .add_message::<ToolQueryHandled>()
        .add_message::<ServiceRequest>()
        .add_message::<LayoutSnapshotRequest>()
        .add_message::<LayoutSnapshotResponse>()
        .add_message::<LayoutApplyResponse>()
        .add_systems(
            Update,
            (open_page, read, update, select_tab).in_set(ToolCallSet::Dispatch),
        )
        .add_systems(
            Update,
            route_queries
                .in_set(ToolQuerySet::Route)
                .after(ServiceMessageSet),
        )
        .add_systems(
            Update,
            (
                forward_apply_responses.after(crate::apply::Respond),
                forward_snapshots,
            ),
        )
        .add_systems(
            Update,
            (route_read, route_select_tab, route_open_page).in_set(CliToolSet::Route),
        );
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum PaneDirection {
    Top,
    Right,
    Bottom,
    Left,
}

impl From<PaneDirection> for AgentPaneDirection {
    fn from(value: PaneDirection) -> Self {
        match value {
            PaneDirection::Top => Self::Top,
            PaneDirection::Right => Self::Right,
            PaneDirection::Bottom => Self::Bottom,
            PaneDirection::Left => Self::Left,
        }
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenPageTool {
    url: String,
    direction: Option<PaneDirection>,
    #[serde(default)]
    focus: bool,
    #[serde(default)]
    target: Option<String>,
}

fn open_page(
    mut commands: Commands,
    requests: Populated<
        (Entity, &Name, Option<&ProcessAnchor>, &OpenPageTool),
        Added<OpenPageTool>,
    >,
) {
    for (entity, name, anchor, args) in &requests {
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let command = (|| -> Result<AgentRequest, String> {
            if args.url.trim().is_empty() {
                return Err("open_page.url is empty".to_string());
            }
            if let Some(raw_target) = target.as_deref() {
                TargetSpec::parse(raw_target).map_err(|error| error.to_string())?;
                return AgentRequest::try_from(AgentPayload(&AgentOpenBeside {
                    anchor: anchor.map(|anchor| anchor.0),
                    target,
                    direction: args.direction.map(Into::into),
                    url: args.url.clone(),
                    focus: args.focus,
                }));
            }
            let anchor = ProcessAnchor::required(anchor, name.as_str())
                .map_err(|error| error.to_string())?;
            AgentRequest::try_from(AgentPayload(&AgentOpenBeside {
                anchor: Some(anchor),
                target: None,
                direction: args.direction.map(Into::into),
                url: args.url.clone(),
                focus: args.focus,
            }))
        })();
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn route_queries(
    mut queries: PopulatedMessageReader<ToolQueryRequest>,
    targets: LayoutTargets,
    mut snapshots: MessageWriter<LayoutSnapshotRequest>,
    mut handled: MessageWriter<ToolQueryHandled>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in queries.read() {
        if request.query.id == AgentReadLayout::ID {
            handled.write(ToolQueryHandled(request.request_id));
            match serde_json::from_slice::<AgentReadLayout>(&request.query.body) {
                Ok(query) => {
                    snapshots.write(LayoutSnapshotRequest {
                        request_id: request.request_id.0,
                        anchor: query.anchor,
                        space_id: query.space_id,
                        target: query.target,
                    });
                }
                Err(error) => {
                    service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                        AgentQueryResult::text(request.request_id, Err(error.to_string())),
                    )));
                }
            }
        } else if request.query.id == AgentResolveTarget::ID {
            handled.write(ToolQueryHandled(request.request_id));
            let result = serde_json::from_slice::<AgentResolveTarget>(&request.query.body)
                .map_err(|error| error.to_string())
                .and_then(|query| {
                    let spec =
                        TargetSpec::parse(&query.target).map_err(|error| error.to_string())?;
                    let resolved = targets.resolve(&spec, None)?;
                    serde_json::to_string(&ResolvedTarget::from(&resolved))
                        .map_err(|error| error.to_string())
                });
            service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::text(request.request_id, result),
            )));
        }
    }
}

fn forward_apply_responses(
    mut responses: PopulatedMessageReader<LayoutApplyResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let result = match response.result.clone() {
            Ok(snapshot) => match serde_json::to_string(&snapshot) {
                Ok(json) => AgentCommandResult::Text(json),
                Err(error) => AgentCommandResult::Error(error.to_string()),
            },
            Err(message) => AgentCommandResult::Error(message),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentCommandResponse {
            request_id: AgentRequestId(response.request_id),
            result,
        }));
    }
}

fn forward_snapshots(
    mut responses: PopulatedMessageReader<LayoutSnapshotResponse>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        let result = response
            .result
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|snapshot| match &response.resolved {
                Some(resolved) => Ok(json!({
                    "space_id": resolved.space_id,
                    "tab_id": resolved.tab_id,
                    "tab_index": resolved.tab_index,
                    "pane_id": resolved.pane_id,
                    "process_id": resolved.process_id.map(|id| id.to_string()),
                    "layout": snapshot,
                })
                .to_string()),
                None => serde_json::to_string(snapshot).map_err(|e| e.to_string()),
            });
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(AgentRequestId(response.request_id), result),
        )));
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadLayoutTool {
    #[serde(default)]
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectTabTool {
    #[serde(default)]
    index: Option<u8>,
    #[serde(default)]
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(transparent)]
struct UpdateLayoutTool(layout::LayoutSnapshot);

fn read(
    mut commands: Commands,
    calls: Populated<(Entity, Option<&ProcessAnchor>, &ReadLayoutTool), AddedTool<ReadLayoutTool>>,
) {
    for (request, anchor, args) in &calls {
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let query = match target.as_deref().map(TargetSpec::parse) {
            Some(Err(error)) => Err(error.to_string()),
            _ => AgentRequest::try_from(AgentPayload(&AgentReadLayout {
                anchor: anchor.map(|anchor| anchor.0),
                space_id: None,
                target,
            })),
        };
        commands.entity(request).insert(ToolQuery(query));
    }
}

fn update(
    mut commands: Commands,
    requests: Populated<(Entity, &UpdateLayoutTool), AddedTool<UpdateLayoutTool>>,
) {
    for (entity, args) in &requests {
        commands
            .entity(entity)
            .insert(ToolCommand(AgentRequest::try_from(AgentPayload(
                &AgentUpdateLayout {
                    layout: args.0.clone(),
                },
            ))));
    }
}

fn select_tab(
    mut commands: Commands,
    requests: Populated<(Entity, &SelectTabTool), AddedTool<SelectTabTool>>,
) {
    for (entity, args) in &requests {
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let command = if args.index.is_some() && target.is_some() {
            Err("select_tab accepts either index or target, not both".to_string())
        } else if let Some(raw_target) = target.as_deref() {
            TargetSpec::parse(raw_target)
                .map_err(|error| error.to_string())
                .and_then(|_| {
                    AgentRequest::try_from(AgentPayload(&AgentSelectTab {
                        index: None,
                        target: Some(raw_target.to_string()),
                    }))
                })
        } else if let Some(index) = args.index {
            if (1..=8).contains(&index) {
                AgentRequest::try_from(AgentPayload(&AgentSelectTab {
                    index: Some(index),
                    target: None,
                }))
            } else {
                Err(format!(
                    "select_tab.index must be between 1 and 8, got {index}"
                ))
            }
        } else {
            Err("select_tab requires index or target".to_string())
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn route_read(
    invocations: Populated<(Entity, &CliInvocation, &AgentLayoutRead), Added<AgentLayoutRead>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        if let Some(raw_target) = command.target.as_deref() {
            if let Err(error) = TargetSpec::parse(raw_target) {
                responder.fail(entity, json, error.to_string());
                continue;
            }
            args.insert("target".into(), raw_target.into());
        }
        responder.spawn_tool(
            entity,
            &invocation.command,
            json,
            anchor,
            profile,
            "read_layout",
            Value::Object(args),
        );
    }
}

fn route_select_tab(
    invocations: Populated<
        (Entity, &CliInvocation, &AgentLayoutSelectTab),
        Added<AgentLayoutSelectTab>,
    >,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        if command.index.is_some() && command.target.is_some() {
            responder.fail(
                entity,
                json,
                "layout select-tab accepts either INDEX or --target, not both".into(),
            );
            continue;
        }
        if let Some(raw_target) = command.target.as_deref() {
            if let Err(error) = TargetSpec::parse(raw_target) {
                responder.fail(entity, json, error.to_string());
                continue;
            }
            responder.spawn_tool(
                entity,
                &invocation.command,
                json,
                anchor,
                profile,
                "select_tab",
                json!({ "target": raw_target }),
            );
            continue;
        }
        let Some(index) = command.index else {
            responder.fail(
                entity,
                json,
                "layout select-tab requires an INDEX (1-8) or --target".into(),
            );
            continue;
        };
        responder.spawn_tool(
            entity,
            &invocation.command,
            json,
            anchor,
            profile,
            "select_tab",
            json!({ "index": index }),
        );
    }
}

fn route_open_page(
    invocations: Populated<
        (Entity, &CliInvocation, &AgentLayoutOpenPage),
        Added<AgentLayoutOpenPage>,
    >,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        let target = command.target.as_deref().unwrap_or("auto");
        if target == "auto" {
            let Some(url) = command
                .url
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                responder.fail(entity, json, "URL is required when --in is auto".into());
                continue;
            };
            if let Some(raw_target) = command.tmux_target.as_deref() {
                if let Err(error) = TargetSpec::parse(raw_target) {
                    responder.fail(entity, json, error.to_string());
                    continue;
                }
                args.insert("target".into(), raw_target.into());
            }
            args.insert("url".into(), url.into());
            if let Some(direction) = &command.direction {
                args.insert("direction".into(), direction.clone().into());
            }
            if command.focus {
                args.insert("focus".into(), json!(true));
            }
            responder.spawn_tool(
                entity,
                &invocation.command,
                json,
                anchor,
                profile,
                "open_page",
                Value::Object(args),
            );
            continue;
        }
        if command.tmux_target.is_some() {
            responder.fail(
                entity,
                json,
                format!("--target is only supported with --in auto (got --in {target})"),
            );
            continue;
        }
        if command.direction.is_some() || command.focus {
            responder.fail(
                entity,
                json,
                format!(
                    "--direction and --focus are only supported with --in auto (got --in {target})"
                ),
            );
            continue;
        }
        let command_id = match target {
            "place" => "open_in_place",
            "stack" => "open_in_new_stack",
            "tab" => "open_in_new_tab",
            "space" => "open_in_new_space",
            other => {
                responder.fail(entity, json, format!("unknown --in target: {other}"));
                continue;
            }
        };
        if let Some(url) = &command.url {
            args.insert("url".into(), url.clone().into());
        }
        let request = responder.spawn_tool(
            entity,
            &invocation.command,
            json,
            anchor,
            profile,
            command_id,
            Value::Object(args),
        );
        responder
            .commands
            .entity(request)
            .insert(ToolCommandFallback);
    }
}
