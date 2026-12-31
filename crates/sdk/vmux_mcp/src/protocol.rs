use std::error::Error;
use std::fmt;
use std::future::IntoFuture;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_state::condition::in_state;
use serde_json::{Value, json};
use tokio::task;
use vmux_api::protocol::{AgentCommandResult, ServiceMessage};
use vmux_ecs::ProcessAnchor;
use vmux_ecs::cli::CliWake;
use vmux_tool::{
    AsyncToolExecution, Call, Catalog, CatalogQuery, CommandCall, CommandOutput, DispatchFlush,
    ExecutionContext, Executor, Invocation, QueryCall, ToolDispatchError, ToolDispatchSet,
    ToolRequestSet, ToolResolveSet, UnclaimedToolInvocation,
};

use crate::ExternalListOutcome;
use crate::bridge::{BridgeCommand, BridgeQuery, MergedLiveCommands};
use crate::disclosure::{
    CompactTools, DescribeToolsQuery, DisclosureCatalog, DisclosurePlugin, ExternalCatalog,
    ListToolsQuery, MetaTools, ToolDisclosureMode,
};
use crate::mcp_gateway::ExternalToolOutput;
pub(crate) use crate::request::{
    AttachCatalog, AttachInvocation, McpConfig, McpInput, McpMethod, McpOutcome, McpOutput,
    McpParams, McpProtocolError, McpRequestId, McpRequestSequence, McpRouted, McpRuntime,
    ParsedCallTool,
};
pub use vmux_tool::{
    AsyncToolExecution as McpExecution, ExecutionContext as McpRequest,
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

impl Error for McpCommandError {}

pub struct Response(pub Value);

impl From<&str> for Response {
    fn from(message: &str) -> Self {
        Self(json!({ "isError": true, "content": [{ "type": "text", "text": message }] }))
    }
}

impl TryFrom<AgentCommandResult> for Response {
    type Error = McpCommandError;

    fn try_from(result: AgentCommandResult) -> Result<Self, Self::Error> {
        Value::try_from(CommandOutput(result))
            .map(Self)
            .map_err(McpCommandError::Failed)
    }
}

impl From<ServiceMessage> for Response {
    fn from(response: ServiceMessage) -> Self {
        let ServiceMessage::AgentQueryResult(result) = response else {
            return Self::from("unexpected agent query response");
        };
        if result.is_error {
            return Self::from(result.content.as_str());
        }
        let mut content = vec![json!({"type": "text", "text": result.content})];
        if let Some(image) = result.image {
            let data = STANDARD.encode(&image.png);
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
                    DispatchFlush,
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
                    (receive_requests, ApplyDeferred, route_request)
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
                    (ApplyDeferred, poll_tool_tasks, ApplyDeferred)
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
pub struct Server {
    next_request_sequence: u64,
}

fn receive_requests(
    mut input: PopulatedMessageReader<McpInput>,
    mut server: Single<(&mut Server, &McpConfig)>,
    mut commands: Commands,
) {
    let (ref mut server, config) = *server;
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
            ExecutionContext {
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
    mut commands: Commands,
    configs: Query<&McpConfig>,
    executor: Executor,
    requests: Populated<
        (Entity, &McpMethod, &McpParams, &McpRequestSequence),
        (With<ExecutionContext>, Without<McpRouted>),
    >,
    wake: Option<Res<CliWake>>,
) {
    let Ok(config) = configs.single().cloned() else {
        return;
    };
    let Some((entity, method, params, _)) =
        requests.iter().min_by_key(|(_, _, _, sequence)| sequence.0)
    else {
        return;
    };
    if requests.iter().count() > 1
        && let Some(wake) = wake
    {
        wake.0.unpark();
    }
    commands.entity(entity).insert(McpRouted);
    match method.0.as_str() {
        "initialize" => {
            let version = params
                .0
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-11-25");
            commands.entity(entity).insert(McpOutcome(Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "vmux", "version": env!("CARGO_PKG_VERSION") }
            }))));
        }
        "tools/list" => commands.queue(AttachCatalog { entity, config }),
        "tools/call" => {
            let (mut name, mut arguments) = (String::new(), Value::Null);
            if let Err(error) = ParsedCallTool::try_from((&params.0, &mut name, &mut arguments)) {
                commands.entity(entity).insert(McpOutcome(Err(error)));
                return;
            }
            let error = match name.as_str() {
                ToolDisclosureMode::LIST_TOOLS => ListToolsQuery::try_from(&arguments)
                    .map(|q| {
                        commands.entity(entity).insert(q);
                        commands.queue(AttachCatalog { entity, config });
                    })
                    .err(),
                ToolDisclosureMode::DESCRIBE_TOOLS => DescribeToolsQuery::try_from(&arguments)
                    .map(|q| {
                        commands.entity(entity).insert(q);
                        commands.queue(AttachCatalog { entity, config });
                    })
                    .err(),
                qualified if crate::mcp_gateway::QualifiedToolName::try_from(qualified).is_ok() => {
                    if let Some(gateway) = config.gateway.clone() {
                        let call =
                            move || ExternalToolOutput::try_from((&gateway, name, arguments));
                        commands.entity(entity).insert(executor.spawn(async move {
                            task::spawn_blocking(call)
                                .await
                                .map_err(|error| error.to_string())?
                                .map(|output| output.0)
                                .map_err(|error| error.to_string())
                        }));
                        None
                    } else {
                        Some(format!("external MCP gateway unavailable for tool: {name}"))
                    }
                }
                _ if config.external_only => Some(format!(
                    "built-in Vmux tools are disabled in external-only mode: {name}"
                )),
                _ => {
                    commands.queue(AttachInvocation {
                        entity,
                        config,
                        name,
                        arguments,
                    });
                    None
                }
            };
            if let Some(error) = error {
                commands.entity(entity).insert(McpOutcome(Err(error)));
            }
        }
        method => {
            commands.entity(entity).insert(McpProtocolError {
                code: -32601,
                message: format!("method not found: {method}"),
            });
        }
    }
}

fn finish_tool_errors(
    mut commands: Commands,
    errors: Populated<(Entity, &ToolDispatchError), (Added<ToolDispatchError>, With<McpRequestId>)>,
) {
    for (entity, error) in &errors {
        commands
            .entity(entity)
            .remove::<Invocation>()
            .remove::<Call>()
            .remove::<ToolDispatchError>()
            .insert(McpOutcome(Err(error.0.clone())));
    }
}

fn finish_unclaimed_tools(
    mut commands: Commands,
    unclaimed: Populated<
        (Entity, &Name),
        (
            Added<UnclaimedToolInvocation>,
            With<McpRequestId>,
            Without<CommandCall>,
            Without<QueryCall>,
            Without<ToolDispatchError>,
            Without<AsyncToolExecution>,
        ),
    >,
) {
    for (entity, name) in &unclaimed {
        commands
            .entity(entity)
            .remove::<Invocation>()
            .remove::<Call>()
            .remove::<UnclaimedToolInvocation>()
            .insert(McpOutcome(Err(format!("unknown tool: {}", name.as_str()))));
    }
}

fn start_list_tools_compact(
    mut commands: Commands,
    configs: Query<&McpConfig>,
    requests: Populated<
        (Entity, &Catalog),
        (
            Added<Catalog>,
            With<McpRequestId>,
            Without<ListToolsQuery>,
            Without<DescribeToolsQuery>,
        ),
    >,
) {
    let external_only = configs.single().is_ok_and(|cfg| cfg.external_only);
    for (entity, request) in &requests {
        let tools = if external_only {
            MetaTools::from(DisclosureCatalog(&[])).0
        } else {
            CompactTools::from(DisclosureCatalog(&request.0)).0
        };
        commands
            .entity(entity)
            .remove::<CatalogQuery>()
            .remove::<Catalog>()
            .insert(McpOutcome(Ok(json!({ "tools": tools }))));
    }
}

fn start_list_tools_full(
    mut commands: Commands,
    executor: Executor,
    configs: Query<&McpConfig>,
    requests: Populated<
        (Entity, &Catalog),
        (
            Added<Catalog>,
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
            .remove::<CatalogQuery>()
            .remove::<Catalog>()
            .insert((
                ListToolsResponse,
                executor.spawn(async move {
                    let mut definitions = if external_only {
                        Vec::new()
                    } else {
                        let mut merged = MergedLiveCommands {
                            profile,
                            definitions,
                        }
                        .await?;
                        merged.retain(|definition| definition.group != "meta");
                        merged
                    };
                    if let Some(gateway) = gateway {
                        let external = task::spawn_blocking(move || {
                            ExternalListOutcome::from((&gateway, None))
                        })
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
    executor: Executor,
    requests: Query<
        (
            Entity,
            &ExecutionContext,
            Option<&ProcessAnchor>,
            &CommandCall,
        ),
        (Added<CommandCall>, With<McpRequestId>),
    >,
) {
    for (entity, execution_context, anchor, result) in &requests {
        let mut request = commands.entity(entity);
        request.remove::<(Invocation, Call, CommandCall)>();
        match result.0.clone() {
            Ok(command) => {
                request.insert(
                    executor.spawn(
                        BridgeCommand {
                            profile: execution_context.profile.clone(),
                            request: command,
                            anchor: anchor.map(|anchor| anchor.0),
                        }
                        .into_future(),
                    ),
                );
            }
            Err(message) => {
                request.insert(McpOutcome(Err(message)));
            }
        }
    }
}

fn start_tool_queries(
    mut commands: Commands,
    executor: Executor,
    requests: Query<
        (Entity, &ExecutionContext, &QueryCall),
        (Added<QueryCall>, With<McpRequestId>),
    >,
) {
    for (entity, execution_context, result) in &requests {
        let mut request = commands.entity(entity);
        request.remove::<(Invocation, Call, QueryCall)>();
        match result.0.clone() {
            Ok(query) => {
                request.insert(
                    executor.spawn(
                        BridgeQuery {
                            profile: execution_context.profile.clone(),
                            query,
                        }
                        .into_future(),
                    ),
                );
            }
            Err(message) => {
                request.insert(McpOutcome(Err(message)));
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
            .insert(McpOutcome(result));
    }
}

#[derive(Component)]
struct ListToolsResponse;

fn build_result_responses(
    mut commands: Commands,
    replies: Query<(Entity, &McpRequestId, &McpOutcome, Has<ListToolsResponse>)>,
    mut output: MessageWriter<McpOutput>,
) {
    for (entity, id, reply, is_list_tools) in &replies {
        let response = match &reply.0 {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id.0, "result": result }),
            Err(message) if is_list_tools => {
                json!({ "jsonrpc": "2.0", "id": id.0, "error": { "code": -32603, "message": message } })
            }
            Err(message) => {
                json!({ "jsonrpc": "2.0", "id": id.0, "result": Response::from(message.as_str()).0 })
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
    use std::io::BufRead;

    use super::*;
    use vmux_api::protocol::{AgentImage, AgentQueryResult, AgentRequestId};

    #[test]
    fn newline_framing_reads_single_json_message() {
        let mut lines = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n".as_slice();
        let request = crate::request::ReadMcpInput::try_from(&mut lines as &mut dyn BufRead)
            .unwrap()
            .0
            .unwrap()
            .0;

        assert_eq!(request["method"], "tools/list");
    }

    #[test]
    fn image_query_result_maps_to_text_and_image_blocks() {
        let resp = Response::from(ServiceMessage::AgentQueryResult(AgentQueryResult {
            request_id: AgentRequestId::new(),
            content: "saved /tmp/shot.png (800×600)".to_string(),
            is_error: false,
            image: Some(AgentImage {
                path: "/tmp/shot.png".into(),
                png: vec![137, 80, 78, 71],
                width: 800,
                height: 600,
            }),
        }))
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
        let v = Response::from(ServiceMessage::AgentQueryResult(AgentQueryResult {
            request_id: AgentRequestId::new(),
            content: "recorded 7.4s → /tmp/x.mp4 (1000000 bytes) + /tmp/x.gif (auto-stopped)"
                .to_string(),
            is_error: false,
            image: None,
        }))
        .0;
        let text = v["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("/tmp/x.mp4"));
        assert!(text.contains("/tmp/x.gif"));
        assert!(text.contains("auto-stopped"));
        assert!(v.get("isError").is_none());
    }
}
