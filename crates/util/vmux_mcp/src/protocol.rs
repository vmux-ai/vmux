use bevy_app::{App, Plugin, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use serde_json::{Value, json};
use std::future::Future;
use std::io::{self, BufRead};
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;
use vmux_api::protocol::{
    AgentCommandResult, AgentListCommands, AgentRequest, AgentRequestId, ClientMessage, ProcessId,
    ServiceMessage,
};
use vmux_ecs::{HostShell, JsonArguments, ProcessAnchor};
use vmux_tool::{
    AcpSessionContext, AcpTerminalContext, ToolCall, ToolCatalog, ToolCatalogRequest, ToolCommand,
    ToolCommandFallback, ToolDefinition, ToolDispatchError, ToolDispatchFlush, ToolDispatchSet,
    ToolInvocation, ToolQuery, ToolRegistryPlugin, ToolRequestSet, ToolResolveSet,
};
use vmux_transport::service::ServiceConnection;

use base64::Engine;

pub struct McpPlugin;

impl Plugin for McpPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<ToolRegistryPlugin>() {
            app.add_plugins(ToolRegistryPlugin);
        }
        app.add_message::<McpInput>()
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
                    McpSet::StartTasks,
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
                        start_list_tools,
                        start_tool_commands,
                        start_tool_queries,
                        bevy_ecs::schedule::ApplyDeferred,
                        start_tasks,
                        bevy_ecs::schedule::ApplyDeferred,
                        poll_tool_tasks,
                        bevy_ecs::schedule::ApplyDeferred,
                    )
                        .chain()
                        .in_set(McpSet::StartTasks),
                    (build_result_responses, build_error_responses).in_set(McpSet::BuildResponses),
                ),
            );
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
pub(crate) enum McpSet {
    Input,
    Route,
    StartTasks,
    BuildResponses,
    Output,
}

#[derive(Component, Default)]
pub struct McpServer {
    next_request_sequence: u64,
}

#[derive(Component, Clone)]
pub(crate) struct McpConfig {
    pub(crate) anchor: Option<ProcessId>,
    pub(crate) acp_session: bool,
    pub(crate) acp_terminals: bool,
    pub(crate) run_block_timeout: Duration,
    pub(crate) shell: String,
}

#[derive(Component, Clone)]
pub(crate) struct McpRuntime(pub(crate) tokio::runtime::Handle);

#[derive(Message)]
pub(crate) struct McpInput(pub(crate) Value);

#[derive(Message)]
pub(crate) struct McpOutput(pub(crate) Value);

pub struct McpResponse;

impl McpInput {
    pub(crate) fn read(reader: &mut impl BufRead) -> io::Result<Option<Self>> {
        let mut line = String::new();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            return Ok(None);
        }
        let value = serde_json::from_str(line.trim_end())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Ok(Some(Self(value)))
    }
}

impl McpResponse {
    fn initialize(params: &Value) -> Value {
        let protocol_version = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("2025-11-25");
        json!({
            "protocolVersion": protocol_version,
            "capabilities": {
                "tools": {}
            },
            "serverInfo": {
                "name": "vmux",
                "version": env!("CARGO_PKG_VERSION")
            }
        })
    }

    pub fn command_result(result: AgentCommandResult) -> Result<Value, String> {
        match result {
            AgentCommandResult::Ok => Ok(json!({
                "content": [{"type": "text", "text": "ok"}]
            })),
            AgentCommandResult::Text(text) => Ok(json!({
                "content": [{"type": "text", "text": text}]
            })),
            AgentCommandResult::Error(message) => Err(message),
        }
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
                    content.push(json!({
                        "type": "image",
                        "data": data,
                        "mimeType": "image/png"
                    }));
                }
                json!({"content": content})
            }
            _ => Self::error("unexpected agent query response"),
        }
    }

    fn error(message: &str) -> Value {
        json!({
            "isError": true,
            "content": [
                {
                    "type": "text",
                    "text": message
                }
            ]
        })
    }
}

struct AgentBridge;

impl AgentBridge {
    async fn command(request: AgentRequest, anchor: Option<ProcessId>) -> Result<Value, String> {
        let request_id = AgentRequestId::new();
        let connection = ServiceConnection::connect()
            .await
            .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
        connection
            .send(&ClientMessage::AgentRequest {
                request_id,
                anchor,
                request,
            })
            .await
            .map_err(|error| format!("cannot send agent command: {error}"))?;

        loop {
            let Some(message) = connection
                .recv()
                .await
                .map_err(|error| format!("cannot read service response: {error}"))?
            else {
                return Err("vmux_service disconnected".to_string());
            };
            match message {
                ServiceMessage::AgentCommandResult {
                    request_id: received,
                    result,
                } if received == request_id => {
                    return McpResponse::command_result(result);
                }
                ServiceMessage::Error { message } => return Err(message),
                _ => {}
            }
        }
    }

    async fn query(query: AgentRequest) -> Result<Value, String> {
        let connection = ServiceConnection::connect()
            .await
            .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
        let response = Self::query_with(&connection, query).await?;
        Ok(McpResponse::query_response(response))
    }

    async fn query_with(
        connection: &ServiceConnection,
        query: AgentRequest,
    ) -> Result<ServiceMessage, String> {
        let request_id = AgentRequestId::new();
        connection
            .send(&ClientMessage::AgentQuery { request_id, query })
            .await
            .map_err(|error| format!("cannot send query: {error}"))?;
        loop {
            let Some(message) = connection
                .recv()
                .await
                .map_err(|error| format!("cannot read query response: {error}"))?
            else {
                return Err("vmux_service disconnected".to_string());
            };
            if Self::response_request_id(&message) == Some(request_id) {
                return Ok(message);
            }
            if let ServiceMessage::Error { message } = message {
                return Err(message);
            }
        }
    }

    fn response_request_id(message: &ServiceMessage) -> Option<AgentRequestId> {
        match message {
            ServiceMessage::AgentQueryResult(result) => Some(result.request_id),
            _ => None,
        }
    }
}

#[derive(Component)]
pub struct McpRequest {
    run_block_timeout: Duration,
    profile: Option<String>,
}

impl McpRequest {
    pub fn new(run_block_timeout: Duration) -> Self {
        Self {
            run_block_timeout,
            profile: None,
        }
    }

    pub fn with_profile(mut self, profile: Option<String>) -> Self {
        self.profile = profile;
        self
    }

    pub fn run_block_timeout(&self) -> Duration {
        self.run_block_timeout
    }

    pub fn profile(&self) -> Option<&str> {
        self.profile.as_deref()
    }
}

#[derive(Component)]
struct McpRequestId(Value);

#[derive(Component)]
struct McpMethod(String);

#[derive(Component)]
struct McpParams(Value);

#[derive(Component)]
struct McpRequestSequence(u64);

#[derive(Component)]
struct McpRouted;

#[derive(Component)]
struct McpTask(tokio::sync::oneshot::Receiver<Result<Value, String>>);

pub type McpFuture = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;

#[derive(Component)]
#[allow(unknown_lints, vmux_ecs_ownership)]
pub struct McpExecution(Mutex<Option<McpFuture>>);

impl McpExecution {
    pub fn new(future: impl Future<Output = Result<Value, String>> + Send + 'static) -> Self {
        Self(Mutex::new(Some(Box::pin(future))))
    }

    pub fn take(&mut self) -> Option<McpFuture> {
        self.0.get_mut().unwrap().take()
    }
}

#[derive(Component)]
struct McpResult(Result<Value, String>);

#[derive(Component)]
struct McpProtocolError {
    code: i64,
    message: String,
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
    (With<McpRequest>, Without<McpRouted>),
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
            McpRequest::new(config.run_block_timeout),
            Name::new(format!("MCP request {sequence}")),
            McpRequestId(id),
            McpMethod(method),
            McpParams(params),
            McpRequestSequence(sequence),
        ));
    }
}

fn route_request(mut commands: Commands, requests: PendingRequests, configs: Query<&McpConfig>) {
    let Ok(config) = configs.single() else {
        return;
    };
    let Some((entity, method, params, _)) =
        requests.iter().min_by_key(|(_, _, _, sequence)| sequence.0)
    else {
        return;
    };
    commands.entity(entity).insert(McpRouted);

    match method.0.as_str() {
        "initialize" => {
            commands
                .entity(entity)
                .insert(McpResult(Ok(McpResponse::initialize(&params.0))));
        }
        "tools/list" => {
            let mut request = commands.entity(entity);
            request.insert((ToolCatalogRequest, HostShell(config.shell.clone())));
            if config.acp_session {
                request.insert(AcpSessionContext);
            }
            if config.acp_terminals {
                request.insert(AcpTerminalContext);
            }
        }
        "tools/call" => {
            let Some(name) = params.0.get("name").and_then(Value::as_str) else {
                commands
                    .entity(entity)
                    .insert(McpResult(Err("tools/call missing name".to_string())));
                return;
            };
            let arguments = params
                .0
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let mut request = commands.entity(entity);
            request.insert((
                Name::new(name.to_string()),
                JsonArguments(arguments),
                HostShell(config.shell.clone()),
                ToolInvocation,
                ToolCommandFallback,
            ));
            if let Some(anchor) = config.anchor {
                request.insert(ProcessAnchor(anchor));
            }
            if config.acp_session {
                request.insert(AcpSessionContext);
            }
            if config.acp_terminals {
                request.insert(AcpTerminalContext);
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
    errors: Query<(Entity, &ToolDispatchError), (Added<ToolDispatchError>, With<McpRequestId>)>,
) {
    for (entity, error) in &errors {
        commands
            .entity(entity)
            .remove::<ToolInvocation>()
            .remove::<ToolCall>()
            .remove::<ToolDispatchError>()
            .insert(McpResult(Err(error.message().to_string())));
    }
}

fn start_list_tools(
    mut commands: Commands,
    requests: Query<(Entity, &ToolCatalog), (Added<ToolCatalog>, With<McpRequestId>)>,
) {
    for (entity, request) in &requests {
        let mut definitions = request.0.clone();
        commands
            .entity(entity)
            .remove::<ToolCatalogRequest>()
            .remove::<ToolCatalog>()
            .insert(McpExecution::new(async move {
                if let Ok(connection) = ServiceConnection::connect().await
                    && let Ok(ServiceMessage::AgentQueryResult(result)) = AgentBridge::query_with(
                        &connection,
                        AgentRequest::encode(&AgentListCommands)?,
                    )
                    .await
                    && !result.is_error
                    && let Ok(commands) = serde_json::from_str(&result.content)
                {
                    definitions = ToolDefinition::merge_commands(definitions, commands)?;
                }
                Ok(json!({ "tools": definitions }))
            }));
    }
}

fn start_tool_commands(
    mut commands: Commands,
    requests: Query<
        (Entity, Option<&ProcessAnchor>, &ToolCommand),
        (Added<ToolCommand>, With<McpRequestId>),
    >,
) {
    for (entity, anchor, result) in &requests {
        let mut request = commands.entity(entity);
        request
            .remove::<ToolInvocation>()
            .remove::<ToolCall>()
            .remove::<ToolCommand>();
        let command = match result.0.clone() {
            Ok(command) => command,
            Err(message) => {
                request.insert(McpResult(Err(message)));
                continue;
            }
        };
        request.insert(McpExecution::new(AgentBridge::command(
            command,
            anchor.map(|anchor| anchor.0),
        )));
    }
}

fn start_tool_queries(
    mut commands: Commands,
    requests: Query<(Entity, &ToolQuery), (Added<ToolQuery>, With<McpRequestId>)>,
) {
    for (entity, result) in &requests {
        let mut request = commands.entity(entity);
        request
            .remove::<ToolInvocation>()
            .remove::<ToolCall>()
            .remove::<ToolQuery>();
        let query = match result.0.clone() {
            Ok(query) => query,
            Err(message) => {
                request.insert(McpResult(Err(message)));
                continue;
            }
        };
        request.insert(McpExecution::new(AgentBridge::query(query)));
    }
}

fn start_tasks(
    runtimes: Query<&McpRuntime>,
    wake: Res<vmux_ecs::cli::CliWake>,
    mut pending: Query<(Entity, &mut McpExecution), (Added<McpExecution>, With<McpRequestId>)>,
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
            let _ = sender.send(future.await);
            wake.wake();
        }));
        commands
            .entity(entity)
            .remove::<McpExecution>()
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

fn build_result_responses(
    mut commands: Commands,
    replies: Query<(Entity, &McpRequestId, &McpResult)>,
    mut output: MessageWriter<McpOutput>,
) {
    for (entity, id, reply) in &replies {
        let response = match &reply.0 {
            Ok(result) => json!({
                "jsonrpc": "2.0",
                "id": id.0,
                "result": result
            }),
            Err(message) => json!({
                "jsonrpc": "2.0",
                "id": id.0,
                "result": McpResponse::error(message)
            }),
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
