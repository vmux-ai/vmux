use std::fmt;

use base64::Engine;
use bevy::state::condition::in_state;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use serde_json::{Value, json};
use vmux_api::protocol::{AgentCommandResult, ServiceMessage};
use vmux_ecs::ProcessAnchor;
use vmux_tool::{
    AsyncToolExecution, ToolCall, ToolCatalog, ToolCatalogRequest, ToolCommand, ToolCommandOutput,
    ToolDispatchError, ToolDispatchFlush, ToolDispatchSet, ToolExecutionContext, ToolExecutor,
    ToolInvocation, ToolQuery, ToolRequestSet, ToolResolveSet, UnclaimedToolInvocation,
};

use crate::bridge::AgentBridge;
use crate::disclosure::{
    DescribeToolsQuery, DisclosurePlugin, ExternalCatalog, ListToolsQuery, ToolDisclosureMode,
};
pub(crate) use crate::request::{
    McpConfig, McpInput, McpMethod, McpOutput, McpParams, McpProtocolError, McpRequestId,
    McpRequestSequence, McpResult, McpRouted, McpRuntime, RequestRouter,
};
pub use vmux_tool::{
    AsyncToolExecution as McpExecution, ToolExecutionContext as McpRequest,
    ToolExecutionFuture as McpFuture,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpCommandError {
    Failed(String),
}

impl fmt::Display for McpCommandError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for McpCommandError {}

pub struct McpResponse(pub Value);

impl McpResponse {
    pub fn error(message: &str) -> Self {
        Self(json!({ "isError": true, "content": [{ "type": "text", "text": message }] }))
    }
}

impl TryFrom<AgentCommandResult> for McpResponse {
    type Error = McpCommandError;

    fn try_from(result: AgentCommandResult) -> Result<Self, Self::Error> {
        Value::try_from(ToolCommandOutput(result))
            .map(Self)
            .map_err(McpCommandError::Failed)
    }
}

impl From<ServiceMessage> for McpResponse {
    fn from(response: ServiceMessage) -> Self {
        let ServiceMessage::AgentQueryResult(result) = response else {
            return Self::error("unexpected agent query response");
        };
        if result.is_error {
            return Self::error(&result.content);
        }
        let mut content = vec![json!({"type": "text", "text": result.content})];
        if let Some(image) = result.image {
            let data = base64::engine::general_purpose::STANDARD.encode(&image.png);
            content.push(json!({ "type": "image", "data": data, "mimeType": "image/png" }));
        }
        Self(json!({"content": content}))
    }
}

pub struct McpPlugin;

impl Plugin for McpPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DisclosurePlugin)
            .add_message::<McpInput>()
            .add_message::<McpOutput>()
            .configure_sets(
                Update,
                (
                    McpSet::Input,
                    McpSet::Route,
                    ToolResolveSet,
                    ToolRequestSet,
                    ToolDispatchSet,
                    ToolDispatchFlush,
                    McpSet::PrepareTasks,
                    McpSet::RunTasks,
                    McpSet::BuildResponses,
                    McpSet::Output,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    (
                        receive_requests,
                        bevy_ecs::schedule::ApplyDeferred,
                        route_request,
                    )
                        .chain()
                        .in_set(McpSet::Route),
                    (
                        finish_tool_errors,
                        finish_unclaimed_tools,
                        start_list_tools_compact.run_if(in_state(ToolDisclosureMode::Compact)),
                        start_list_tools_full.run_if(in_state(ToolDisclosureMode::Full)),
                        start_tool_commands,
                        start_tool_queries,
                    )
                        .in_set(McpSet::PrepareTasks),
                    (
                        bevy_ecs::schedule::ApplyDeferred,
                        poll_tool_tasks,
                        bevy_ecs::schedule::ApplyDeferred,
                    )
                        .chain()
                        .in_set(McpSet::RunTasks),
                    (build_result_responses, build_error_responses).in_set(McpSet::BuildResponses),
                ),
            );
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
pub(crate) enum McpSet {
    Input,
    Route,
    PrepareTasks,
    RunTasks,
    BuildResponses,
    Output,
}

#[derive(Component, Default)]
pub struct McpServer {
    next_request_sequence: u64,
}

fn receive_requests(
    mut input: MessageReader<McpInput>,
    mut servers: Query<(&mut McpServer, &McpConfig)>,
    mut commands: Commands,
) {
    let Ok((mut server, config)) = servers.single_mut() else {
        return;
    };
    for McpInput(message) in input.read() {
        let Some(id) = message.get("id").cloned() else {
            continue;
        };
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
        let sequence = server.next_request_sequence;
        server.next_request_sequence += 1;
        commands.spawn((
            ToolExecutionContext {
                run_block_timeout: config.run_block_timeout,
                profile: config.profile.clone(),
            },
            Name::new(format!("MCP request {sequence}")),
            McpRequestId(id),
            McpMethod(method),
            McpParams(params),
            McpRequestSequence(sequence),
        ));
    }
}

fn route_request(
    mut router: RequestRouter,
    requests: Query<
        (Entity, &McpMethod, &McpParams, &McpRequestSequence),
        (With<ToolExecutionContext>, Without<McpRouted>),
    >,
    wake: Option<Res<vmux_ecs::cli::CliWake>>,
) {
    let Ok(config) = router.configs.single().cloned() else {
        return;
    };
    let pending_count = requests.iter().count();
    let Some((entity, method, params, _)) =
        requests.iter().min_by_key(|(_, _, _, sequence)| sequence.0)
    else {
        return;
    };
    if pending_count > 1
        && let Some(wake) = wake
    {
        wake.0.unpark();
    }
    router.commands.entity(entity).insert(McpRouted);

    match method.0.as_str() {
        "initialize" => {
            let protocol_version = params
                .0
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-11-25");
            let response = json!({
                "protocolVersion": protocol_version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "vmux", "version": env!("CARGO_PKG_VERSION") }
            });
            router
                .commands
                .entity(entity)
                .insert(McpResult(Ok(response)));
        }
        "tools/list" => {
            router.attach_catalog(entity, &config);
        }
        "tools/call" => {
            let Some(name) = params.0.get("name").and_then(Value::as_str) else {
                router
                    .commands
                    .entity(entity)
                    .insert(McpResult(Err("tools/call missing name".to_string())));
                return;
            };
            let arguments = match params.0.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(value) => value.clone(),
            };
            match name {
                ToolDisclosureMode::LIST_TOOLS => match ListToolsQuery::parse(&arguments) {
                    Ok(query) => {
                        router.commands.entity(entity).insert(query);
                        router.attach_catalog(entity, &config);
                    }
                    Err(error) => {
                        router.commands.entity(entity).insert(McpResult(Err(error)));
                    }
                },
                ToolDisclosureMode::DESCRIBE_TOOLS => match DescribeToolsQuery::parse(&arguments) {
                    Ok(query) => {
                        router.commands.entity(entity).insert(query);
                        router.attach_catalog(entity, &config);
                    }
                    Err(error) => {
                        router.commands.entity(entity).insert(McpResult(Err(error)));
                    }
                },
                ToolDisclosureMode::CALL_TOOL => match RequestRouter::parse_call_tool(&arguments) {
                    Ok((target_name, target_arguments)) => {
                        if let Err(error) =
                            router.dispatch_call(entity, &config, target_name, target_arguments)
                        {
                            router.commands.entity(entity).insert(McpResult(Err(error)));
                        }
                    }
                    Err(error) => {
                        router.commands.entity(entity).insert(McpResult(Err(error)));
                    }
                },
                _ => {
                    if let Err(error) =
                        router.dispatch_call(entity, &config, name.to_string(), arguments)
                    {
                        router.commands.entity(entity).insert(McpResult(Err(error)));
                    }
                }
            }
        }
        method => {
            router.commands.entity(entity).insert(McpProtocolError {
                code: -32601,
                message: format!("method not found: {method}"),
            });
        }
    }
}

fn finish_tool_errors(
    mut commands: Commands,
    errors: Query<(Entity, &ToolDispatchError), (Added<ToolDispatchError>, With<McpRequestId>)>,
) {
    for (entity, error) in &errors {
        commands
            .entity(entity)
            .remove::<ToolInvocation>()
            .remove::<ToolCall>()
            .remove::<ToolDispatchError>()
            .insert(McpResult(Err(error.0.clone())));
    }
}

fn finish_unclaimed_tools(
    mut commands: Commands,
    unclaimed: Query<
        (Entity, &Name),
        (
            Added<UnclaimedToolInvocation>,
            With<McpRequestId>,
            Without<ToolCommand>,
            Without<ToolQuery>,
            Without<ToolDispatchError>,
            Without<AsyncToolExecution>,
        ),
    >,
) {
    for (entity, name) in &unclaimed {
        commands
            .entity(entity)
            .remove::<ToolInvocation>()
            .remove::<ToolCall>()
            .remove::<UnclaimedToolInvocation>()
            .insert(McpResult(Err(format!("unknown tool: {}", name.as_str()))));
    }
}

fn start_list_tools_compact(
    mut commands: Commands,
    configs: Query<&McpConfig>,
    requests: Query<
        (Entity, &ToolCatalog),
        (
            Added<ToolCatalog>,
            With<McpRequestId>,
            Without<ListToolsQuery>,
            Without<DescribeToolsQuery>,
        ),
    >,
) {
    let external_only = configs.single().is_ok_and(|cfg| cfg.external_only);
    for (entity, request) in &requests {
        let tools = if external_only {
            crate::disclosure::DisclosureCatalog(&[]).meta_tools()
        } else {
            crate::disclosure::DisclosureCatalog(&request.0).compact_tools()
        };
        commands
            .entity(entity)
            .remove::<ToolCatalogRequest>()
            .remove::<ToolCatalog>()
            .insert(McpResult(Ok(json!({ "tools": tools }))));
    }
}

fn start_list_tools_full(
    mut commands: Commands,
    executor: ToolExecutor,
    configs: Query<&McpConfig>,
    requests: Query<
        (Entity, &ToolCatalog),
        (
            Added<ToolCatalog>,
            With<McpRequestId>,
            Without<ListToolsQuery>,
            Without<DescribeToolsQuery>,
        ),
    >,
) {
    let config = configs.single().ok().cloned();
    for (entity, request) in &requests {
        let external_only = config.as_ref().is_some_and(|cfg| cfg.external_only);
        let definitions = request.0.clone();
        let profile = config.as_ref().and_then(|cfg| cfg.profile.clone());
        let gateway = config.as_ref().and_then(|cfg| cfg.gateway.clone());
        commands
            .entity(entity)
            .remove::<ToolCatalogRequest>()
            .remove::<ToolCatalog>()
            .insert((
                ListToolsResponse,
                executor.spawn(async move {
                    let mut definitions = if external_only {
                        Vec::new()
                    } else {
                        let mut merged = AgentBridge(profile)
                            .merge_live_commands(definitions)
                            .await?;
                        merged.retain(|definition| definition.group != "meta");
                        merged
                    };
                    if let Some(gateway) = gateway {
                        let external =
                            tokio::task::spawn_blocking(move || gateway.list_tools(None))
                                .await
                                .unwrap_or_default();
                        definitions.extend(Vec::from(ExternalCatalog(&external)));
                    }
                    Ok(json!({ "tools": definitions }))
                }),
            ));
    }
}

fn start_tool_commands(
    mut commands: Commands,
    executor: ToolExecutor,
    requests: Query<
        (
            Entity,
            &ToolExecutionContext,
            Option<&ProcessAnchor>,
            &ToolCommand,
        ),
        (Added<ToolCommand>, With<McpRequestId>),
    >,
) {
    for (entity, execution_context, anchor, result) in &requests {
        let mut request = commands.entity(entity);
        request.remove::<(ToolInvocation, ToolCall, ToolCommand)>();
        match result.0.clone() {
            Ok(command) => {
                request.insert(
                    executor.spawn(
                        AgentBridge(execution_context.profile.clone())
                            .command(command, anchor.map(|anchor| anchor.0)),
                    ),
                );
            }
            Err(message) => {
                request.insert(McpResult(Err(message)));
            }
        }
    }
}

fn start_tool_queries(
    mut commands: Commands,
    executor: ToolExecutor,
    requests: Query<
        (Entity, &ToolExecutionContext, &ToolQuery),
        (Added<ToolQuery>, With<McpRequestId>),
    >,
) {
    for (entity, execution_context, result) in &requests {
        let mut request = commands.entity(entity);
        request.remove::<(ToolInvocation, ToolCall, ToolQuery)>();
        match result.0.clone() {
            Ok(query) => {
                request.insert(
                    executor.spawn(AgentBridge(execution_context.profile.clone()).query(query)),
                );
            }
            Err(message) => {
                request.insert(McpResult(Err(message)));
            }
        }
    }
}

fn poll_tool_tasks(
    mut commands: Commands,
    tasks: Query<(Entity, &AsyncToolExecution), With<McpRequestId>>,
) {
    for (entity, task) in &tasks {
        let result = match task.receiver.try_recv() {
            Some(result) => result,
            None if task.receiver.is_disconnected() => {
                Err("MCP tool task stopped before producing a response".to_string())
            }
            None => continue,
        };
        commands
            .entity(entity)
            .remove::<AsyncToolExecution>()
            .insert(McpResult(result));
    }
}

#[derive(Component)]
struct ListToolsResponse;

fn build_result_responses(
    mut commands: Commands,
    replies: Query<(Entity, &McpRequestId, &McpResult, Has<ListToolsResponse>)>,
    mut output: MessageWriter<McpOutput>,
) {
    for (entity, id, reply, is_list_tools) in &replies {
        let response = match &reply.0 {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id.0, "result": result }),
            Err(message) if is_list_tools => {
                json!({ "jsonrpc": "2.0", "id": id.0, "error": { "code": -32603, "message": message } })
            }
            Err(message) => {
                json!({ "jsonrpc": "2.0", "id": id.0, "result": McpResponse::error(message).0 })
            }
        };
        output.write(McpOutput(response));
        commands.entity(entity).despawn();
    }
}

fn build_error_responses(
    mut commands: Commands,
    errors: Query<(Entity, &McpRequestId, &McpProtocolError)>,
    mut output: MessageWriter<McpOutput>,
) {
    for (entity, id, error) in &errors {
        output.write(McpOutput(json!({
            "jsonrpc": "2.0",
            "id": id.0,
            "error": {
                "code": error.code,
                "message": error.message
            }
        })));
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::protocol::AgentRequestId;

    #[test]
    fn newline_framing_reads_single_json_message() {
        let mut lines = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n".as_slice();
        let request = McpInput::read(&mut lines).unwrap().unwrap().0;

        assert_eq!(request["method"], "tools/list");
    }

    #[test]
    fn image_query_result_maps_to_text_and_image_blocks() {
        let resp = McpResponse::from(ServiceMessage::AgentQueryResult(
            vmux_api::protocol::AgentQueryResult {
                request_id: AgentRequestId::new(),
                content: "saved /tmp/shot.png (800×600)".to_string(),
                is_error: false,
                image: Some(vmux_api::protocol::AgentImage {
                    path: "/tmp/shot.png".into(),
                    png: vec![137, 80, 78, 71],
                    width: 800,
                    height: 600,
                }),
            },
        ))
        .0;
        let content = resp["content"].as_array().unwrap();
        assert_eq!(content.len(), 2);
        assert_eq!(content[0]["type"], "text");
        assert!(
            content[0]["text"]
                .as_str()
                .unwrap()
                .contains("/tmp/shot.png")
        );
        assert!(content[0]["text"].as_str().unwrap().contains("800"));
        assert_eq!(content[1]["type"], "image");
        assert_eq!(content[1]["mimeType"], "image/png");
        assert_eq!(content[1]["data"], "iVBORw==");
    }

    #[test]
    fn recording_maps_to_text_block() {
        let v = McpResponse::from(ServiceMessage::AgentQueryResult(
            vmux_api::protocol::AgentQueryResult {
                request_id: AgentRequestId::new(),
                content: "recorded 7.4s → /tmp/x.mp4 (1000000 bytes) + /tmp/x.gif (auto-stopped)"
                    .to_string(),
                is_error: false,
                image: None,
            },
        ))
        .0;
        let text = v["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("/tmp/x.mp4"));
        assert!(text.contains("/tmp/x.gif"));
        assert!(text.contains("auto-stopped"));
        assert!(v.get("isError").is_none());
    }
}
