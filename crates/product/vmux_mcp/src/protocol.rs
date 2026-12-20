use base64::Engine;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use serde_json::{Value, json};
use vmux_api::protocol::{AgentCommandResult, ServiceMessage};
use vmux_ecs::ProcessAnchor;
use vmux_tool::{
    AsyncToolExecution, ToolCall, ToolCatalog, ToolCatalogRequest, ToolCommand, ToolCommandOutput,
    ToolDispatchError, ToolDispatchFlush, ToolDispatchSet, ToolExecutionContext, ToolInvocation,
    ToolQuery, ToolRegistryPlugin, ToolRequestSet, ToolResolveSet, UnclaimedToolInvocation,
};

use crate::bridge::AgentBridge;
use crate::disclosure::{
    DescribeToolsQuery, DisclosurePlugin, ExternalCatalog, ListToolsQuery, ToolDisclosureMode,
};
pub(crate) use crate::request::{
    McpConfig, McpInput, McpMethod, McpOutput, McpParams, McpProtocolError, McpRequestId,
    McpRequestSequence, McpResult, McpRouted, McpRuntime, McpTask, RequestRouter, WakeGuard,
};
pub use vmux_tool::{
    AsyncToolExecution as McpExecution, ToolExecutionContext as McpRequest,
    ToolExecutionFuture as McpFuture,
};

pub struct McpResponse;

impl McpResponse {
    fn initialize(params: &Value) -> Value {
        let protocol_version = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("2025-11-25");
        json!({
            "protocolVersion": protocol_version,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "vmux", "version": env!("CARGO_PKG_VERSION") }
        })
    }

    pub fn command_result(result: AgentCommandResult) -> Result<Value, String> {
        Value::try_from(ToolCommandOutput(result))
    }

    pub fn query_response(response: ServiceMessage) -> Value {
        match response {
            ServiceMessage::AgentQueryResult(result) => {
                if result.is_error {
                    return Self::error(&result.content);
                }
                let mut content = vec![json!({"type": "text", "text": result.content})];
                if let Some(image) = result.image {
                    let data = base64::engine::general_purpose::STANDARD.encode(&image.png);
                    content.push(json!({ "type": "image", "data": data, "mimeType": "image/png" }));
                }
                json!({"content": content})
            }
            _ => Self::error("unexpected agent query response"),
        }
    }

    fn error(message: &str) -> Value {
        json!({ "isError": true, "content": [{ "type": "text", "text": message }] })
    }
}

pub struct McpPlugin;

impl Plugin for McpPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<ToolRegistryPlugin>() {
            app.add_plugins(ToolRegistryPlugin);
        }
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
                        start_list_tools,
                        start_tool_commands,
                        start_tool_queries,
                    )
                        .in_set(McpSet::PrepareTasks),
                    (
                        bevy_ecs::schedule::ApplyDeferred,
                        start_tasks,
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

type PendingRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static McpMethod,
        &'static McpParams,
        &'static McpRequestSequence,
    ),
    (With<ToolExecutionContext>, Without<McpRouted>),
>;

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
    requests: PendingRequests,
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
        vmux_ecs::cli::CliWakeOps(&wake).wake();
    }
    router.commands.entity(entity).insert(McpRouted);

    match method.0.as_str() {
        "initialize" => {
            router
                .commands
                .entity(entity)
                .insert(McpResult(Ok(McpResponse::initialize(&params.0))));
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

fn start_list_tools(
    mut commands: Commands,
    mode: Res<ToolDisclosureMode>,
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
        if *mode == ToolDisclosureMode::Compact {
            let tools = if external_only {
                crate::disclosure::DisclosureCatalog::meta_tools(&[])
            } else {
                crate::disclosure::DisclosureCatalog::compact_tools(&request.0)
            };
            commands
                .entity(entity)
                .remove::<ToolCatalogRequest>()
                .remove::<ToolCatalog>()
                .insert(McpResult(Ok(json!({ "tools": tools }))));
            continue;
        }
        let definitions = request.0.clone();
        let profile = config.as_ref().and_then(|cfg| cfg.profile.clone());
        let gateway = config.as_ref().and_then(|cfg| cfg.gateway.clone());
        commands
            .entity(entity)
            .remove::<ToolCatalogRequest>()
            .remove::<ToolCatalog>()
            .insert((
                ListToolsResponse,
                AsyncToolExecution::new(async move {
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
                        definitions.extend(ExternalCatalog(&external).to_definitions());
                    }
                    Ok(json!({ "tools": definitions }))
                }),
            ));
    }
}

fn start_tool_commands(
    mut commands: Commands,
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
                request.insert(AsyncToolExecution::new(
                    AgentBridge(execution_context.profile.clone())
                        .command(command, anchor.map(|anchor| anchor.0)),
                ));
            }
            Err(message) => {
                request.insert(McpResult(Err(message)));
            }
        }
    }
}

fn start_tool_queries(
    mut commands: Commands,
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
                request.insert(AsyncToolExecution::new(
                    AgentBridge(execution_context.profile.clone()).query(query),
                ));
            }
            Err(message) => {
                request.insert(McpResult(Err(message)));
            }
        }
    }
}

fn start_tasks(
    runtimes: Query<&McpRuntime>,
    wake: Res<vmux_ecs::cli::CliWake>,
    mut pending: Query<
        (Entity, &mut AsyncToolExecution),
        (Added<AsyncToolExecution>, With<McpRequestId>),
    >,
    mut commands: Commands,
) {
    let Ok(runtime) = runtimes.single() else {
        return;
    };
    for (entity, mut pending) in &mut pending {
        let future = pending
            .0
            .get_mut()
            .unwrap()
            .take()
            .expect("pending MCP task must own its future");
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let wake = wake.as_ref().clone();
        drop(runtime.0.spawn(async move {
            let _wake = WakeGuard(wake);
            let _ = sender.send(future.await);
        }));
        commands
            .entity(entity)
            .remove::<AsyncToolExecution>()
            .insert(McpTask(receiver));
    }
}

fn poll_tool_tasks(mut commands: Commands, mut tasks: Query<(Entity, &mut McpTask)>) {
    for (entity, mut task) in &mut tasks {
        let result = match task.0.try_recv() {
            Ok(result) => result,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => continue,
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                Err("MCP tool task stopped before producing a response".to_string())
            }
        };
        commands
            .entity(entity)
            .remove::<McpTask>()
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
                json!({ "jsonrpc": "2.0", "id": id.0, "result": McpResponse::error(message) })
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
        let resp = McpResponse::query_response(ServiceMessage::AgentQueryResult(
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
        ));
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
        let v = McpResponse::query_response(ServiceMessage::AgentQueryResult(
            vmux_api::protocol::AgentQueryResult {
                request_id: AgentRequestId::new(),
                content: "recorded 7.4s → /tmp/x.mp4 (1000000 bytes) + /tmp/x.gif (auto-stopped)"
                    .to_string(),
                is_error: false,
                image: None,
            },
        ));
        let text = v["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("/tmp/x.mp4"));
        assert!(text.contains("/tmp/x.gif"));
        assert!(text.contains("auto-stopped"));
        assert!(v.get("isError").is_none());
    }
}
