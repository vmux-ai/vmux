use std::path::PathBuf;
use std::time::Duration;

use bevy_app::{App, Plugin, PreStartup, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::sync::oneshot::error::TryRecvError;
use tokio::time::timeout as tokio_timeout;
use vmux_api::protocol::{AgentCommandResult, AgentImage, AgentQueryResult};
use vmux_ecs::ProcessAnchor;
use vmux_ecs::cli::{CliOutcome, CliWake};
use vmux_mcp::protocol::McpExecution;
use vmux_profile::ServicePaths;
use vmux_tool::{
    Call, CliEnvAnchor, CliFail, CliRenderedOutput, CliToolCall, CliToolCompleted, CliToolSet,
    CommandCall, DispatchFlush, Invocation, QueryCall, ToolDispatchError, ToolResolveSet,
};
use vmux_transport::service::{ServiceRpc, ServiceRpcCommand, ServiceRpcQuery};

use crate::platform::{CliEnvConfig, ProcessCliEnv, SavedImagePath};

mod format;
mod route;

pub(crate) struct AgentCliPlugin;

impl Plugin for AgentCliPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<CliEnvConfig>() {
            app.insert_resource(CliEnvConfig::from(ProcessCliEnv));
        }
        app.configure_sets(
            Update,
            (
                CliToolSet::Decode,
                CliToolSet::DecodeFlush,
                CliToolSet::Route,
                CliToolSet::RouteFlush,
                ToolResolveSet,
            )
                .chain(),
        )
        .configure_sets(
            Update,
            (
                DispatchFlush,
                CliToolSet::Start,
                CliToolSet::Poll,
                CliToolSet::PollFlush,
                CliToolSet::Format,
                CliToolSet::FormatFlush,
                CliToolSet::FormatFallback,
                CliToolSet::FormatFallbackFlush,
                CliToolSet::Finish,
            )
                .chain(),
        )
        .add_plugins((route::RoutePlugin, format::FormatPlugin))
        .add_systems(PreStartup, spawn_runtime)
        .add_systems(Update, ApplyDeferred.in_set(CliToolSet::RouteFlush))
        .add_systems(
            Update,
            (finish_errors, start_commands, start_queries).in_set(CliToolSet::Start),
        )
        .add_systems(
            Update,
            (poll_tasks, poll_executions).in_set(CliToolSet::Poll),
        )
        .add_systems(Update, ApplyDeferred.in_set(CliToolSet::PollFlush))
        .add_systems(Update, ApplyDeferred.in_set(CliToolSet::FormatFlush))
        .add_systems(
            Update,
            ApplyDeferred.in_set(CliToolSet::FormatFallbackFlush),
        )
        .add_systems(Update, emit_output.in_set(CliToolSet::Finish));
    }
}

struct CliToolOutcome {
    text: String,
    image: Option<AgentImage>,
    command_ok: bool,
}

impl TryFrom<AgentCommandResult> for CliToolOutcome {
    type Error = String;

    fn try_from(result: AgentCommandResult) -> Result<Self, Self::Error> {
        match result {
            AgentCommandResult::Ok => Ok(Self {
                text: String::new(),
                image: None,
                command_ok: true,
            }),
            AgentCommandResult::Text(text) => Ok(Self {
                text,
                image: None,
                command_ok: false,
            }),
            AgentCommandResult::Error(message) => Err(message),
        }
    }
}

impl TryFrom<(AgentQueryResult, Option<PathBuf>)> for CliToolOutcome {
    type Error = String;

    fn try_from(
        (mut result, out_path): (AgentQueryResult, Option<PathBuf>),
    ) -> Result<Self, Self::Error> {
        if result.is_error {
            return Err(result.content);
        }
        if let (Some(target), Some(image)) = (out_path, result.image.as_mut()) {
            image.path = SavedImagePath::try_from((target.as_path(), image.png.as_slice()))?.0;
        }
        Ok(Self {
            text: result.content,
            image: result.image,
            command_ok: false,
        })
    }
}

#[derive(Component, Clone)]
struct CliToolRuntime(Handle);

#[derive(Component)]
struct CliToolTask(oneshot::Receiver<Result<CliToolOutcome, String>>);

fn spawn_runtime(world: &mut World) {
    let anchor = world.resource::<CliEnvConfig>().anchor.clone();
    world.insert_resource(CliEnvAnchor(anchor));
    if let Ok(handle) = Handle::try_current() {
        world.insert_resource(vmux_ecs::AsyncRuntime::from_handle(handle.clone()));
        world.spawn((Name::new("CLI tool runtime"), CliToolRuntime(handle)));
    }
}

fn finish_errors(
    mut commands: Commands,
    errors: Query<(Entity, &CliToolCall, &ToolDispatchError), Added<ToolDispatchError>>,
) {
    for (entity, request, error) in &errors {
        commands.queue(CliFail {
            invocation: request.invocation,
            json: request.json,
            error: error.0.clone(),
        });
        commands.entity(entity).despawn();
    }
}

fn start_commands(
    runtimes: Query<&CliToolRuntime>,
    wake: Res<CliWake>,
    requests: Query<
        (Entity, &CliToolCall, Option<&ProcessAnchor>, &CommandCall),
        Added<CommandCall>,
    >,
    mut commands: Commands,
) {
    let Ok(runtime) = runtimes.single() else {
        return;
    };
    for (entity, request, anchor, result) in &requests {
        commands
            .entity(entity)
            .remove::<(Invocation, Call, CommandCall)>();
        let command = match result.0.clone() {
            Ok(command) => command,
            Err(message) => {
                commands.queue(CliFail {
                    invocation: request.invocation,
                    json: request.json,
                    error: message,
                });
                commands.entity(entity).despawn();
                continue;
            }
        };
        let anchor = anchor.map(|anchor| anchor.0);
        let socket = ServicePaths::from(request.profile.as_deref()).socket();
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_ref().clone();
        drop(runtime.0.spawn(async move {
            let timeout = Duration::from_secs(65);
            let rpc = ServiceRpc { socket, timeout };
            let outcome = tokio_timeout(
                timeout,
                ServiceRpcCommand {
                    rpc: &rpc,
                    request: command,
                    anchor,
                },
            )
            .await
            .map_err(|_| "vmux_service timed out waiting for command response".to_string())
            .and_then(|result| {
                result
                    .map_err(|error| error.to_string())
                    .and_then(CliToolOutcome::try_from)
            });
            let _ = sender.send(outcome);
            wake.0.unpark();
        }));
        commands.entity(entity).insert(CliToolTask(receiver));
    }
}

fn start_queries(
    runtimes: Query<&CliToolRuntime>,
    wake: Res<CliWake>,
    requests: Query<(Entity, &CliToolCall, &QueryCall), Added<QueryCall>>,
    mut commands: Commands,
) {
    let Ok(runtime) = runtimes.single() else {
        return;
    };
    for (entity, request, result) in &requests {
        commands
            .entity(entity)
            .remove::<(Invocation, Call, QueryCall)>();
        let query = match result.0.clone() {
            Ok(query) => query,
            Err(message) => {
                commands.queue(CliFail {
                    invocation: request.invocation,
                    json: request.json,
                    error: message,
                });
                commands.entity(entity).despawn();
                continue;
            }
        };
        let out_path = request.out_path.clone();
        let socket = ServicePaths::from(request.profile.as_deref()).socket();
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_ref().clone();
        drop(runtime.0.spawn(async move {
            let timeout = Duration::from_secs(65);
            let rpc = ServiceRpc { socket, timeout };
            let outcome = tokio_timeout(timeout, ServiceRpcQuery { rpc: &rpc, query })
                .await
                .map_err(|_| "vmux_service timed out waiting for query response".to_string())
                .and_then(|result| {
                    result
                        .map_err(|error| error.to_string())
                        .and_then(|response| CliToolOutcome::try_from((response, out_path)))
                });
            let _ = sender.send(outcome);
            wake.0.unpark();
        }));
        commands.entity(entity).insert(CliToolTask(receiver));
    }
}

fn poll_executions(mut commands: Commands, requests: Query<(Entity, &CliToolCall, &McpExecution)>) {
    for (entity, request, execution) in &requests {
        let outcome = match execution.receiver.try_recv() {
            Some(Ok(value)) => {
                let text = value
                    .get("content")
                    .and_then(|content| content.as_array())
                    .and_then(|items| items.first())
                    .and_then(|item| item.get("text"))
                    .and_then(|text| text.as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| value.to_string());
                if value
                    .get("isError")
                    .and_then(|flag| flag.as_bool())
                    .unwrap_or(false)
                {
                    Err(text)
                } else {
                    let command_ok = text == "ok";
                    Ok(CliToolOutcome {
                        text,
                        image: None,
                        command_ok,
                    })
                }
            }
            Some(Err(error)) => Err(error),
            None if execution.receiver.is_disconnected() => {
                Err("CLI tool task stopped before producing a response".to_string())
            }
            None => continue,
        };
        commands
            .entity(entity)
            .remove::<(Invocation, Call, McpExecution)>();
        match outcome {
            Ok(outcome) => {
                commands.entity(entity).insert(CliToolCompleted {
                    text: outcome.text,
                    image: outcome.image,
                    command_ok: outcome.command_ok,
                });
            }
            Err(error) => {
                commands.queue(CliFail {
                    invocation: request.invocation,
                    json: request.json,
                    error,
                });
                commands.entity(entity).despawn();
            }
        }
    }
}

fn poll_tasks(mut commands: Commands, mut tasks: Query<(Entity, &CliToolCall, &mut CliToolTask)>) {
    for (entity, request, mut task) in &mut tasks {
        let outcome = match task.0.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => continue,
            Err(TryRecvError::Closed) => {
                Err("CLI tool task stopped before producing a response".to_string())
            }
        };
        commands.entity(entity).remove::<CliToolTask>();
        match outcome {
            Ok(outcome) => {
                commands.entity(entity).insert(CliToolCompleted {
                    text: outcome.text,
                    image: outcome.image,
                    command_ok: outcome.command_ok,
                });
            }
            Err(error) => {
                commands.queue(CliFail {
                    invocation: request.invocation,
                    json: request.json,
                    error,
                });
                commands.entity(entity).despawn();
            }
        }
    }
}

fn emit_output(
    mut commands: Commands,
    outputs: Query<(Entity, &CliToolCall, &CliRenderedOutput), Added<CliRenderedOutput>>,
) {
    for (entity, request, output) in &outputs {
        match &output.0 {
            Ok(rendered) => {
                if !rendered.is_empty() {
                    println!("{rendered}");
                }
                commands
                    .entity(request.invocation)
                    .insert(CliOutcome::default());
            }
            Err(error) => {
                commands.queue(CliFail {
                    invocation: request.invocation,
                    json: request.json,
                    error: error.clone(),
                });
            }
        }
        commands.entity(entity).despawn();
    }
}
