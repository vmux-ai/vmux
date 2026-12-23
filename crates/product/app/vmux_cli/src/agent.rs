use std::path::PathBuf;
use std::time::Duration;

use bevy_app::{App, Plugin, PreStartup, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use tokio::sync::oneshot;
use vmux_api::protocol::{AgentCommandResult, AgentImage, AgentQueryResult};
use vmux_ecs::ProcessAnchor;
use vmux_ecs::cli::{CliResult, CliWake};
use vmux_mcp::protocol::McpExecution;
use vmux_tool::{
    CliEnvAnchor, CliRenderedOutput, CliResponder, CliToolCompleted, CliToolRequest, CliToolSet,
    ToolCall, ToolCommand, ToolDispatchError, ToolDispatchFlush, ToolInvocation, ToolQuery,
    ToolResolveSet,
};
use vmux_transport::service::ServiceRpc;

use crate::platform::{CliPlatform, Platform};

mod format;
mod route;

pub(crate) struct AgentCliPlugin;

impl Plugin for AgentCliPlugin {
    fn build(&self, app: &mut App) {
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
                ToolDispatchFlush,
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
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(CliToolSet::RouteFlush),
        )
        .add_systems(
            Update,
            (
                finish_errors,
                start_commands,
                start_queries,
                start_executions,
            )
                .in_set(CliToolSet::Start),
        )
        .add_systems(Update, poll_tasks.in_set(CliToolSet::Poll))
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(CliToolSet::PollFlush),
        )
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(CliToolSet::FormatFlush),
        )
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(CliToolSet::FormatFallbackFlush),
        )
        .add_systems(Update, emit_output.in_set(CliToolSet::Finish));
    }
}

struct CliOutcome {
    text: String,
    image: Option<AgentImage>,
    command_ok: bool,
}

impl TryFrom<AgentCommandResult> for CliOutcome {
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

impl TryFrom<(AgentQueryResult, Option<PathBuf>)> for CliOutcome {
    type Error = String;

    fn try_from(
        (mut result, out_path): (AgentQueryResult, Option<PathBuf>),
    ) -> Result<Self, Self::Error> {
        if result.is_error {
            return Err(result.content);
        }
        if let (Some(target), Some(image)) = (out_path, result.image.as_mut()) {
            image.path = Platform::save_image(&target, &image.png)?;
        }
        Ok(Self {
            text: result.content,
            image: result.image,
            command_ok: false,
        })
    }
}

#[derive(Component, Clone)]
struct CliToolRuntime(tokio::runtime::Handle);

#[derive(Component)]
struct CliToolTask(oneshot::Receiver<Result<CliOutcome, String>>);

fn spawn_runtime(world: &mut World) {
    world.insert_resource(CliEnvAnchor(Platform::env_var("VMUX_ANCHOR")));
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        world.spawn((Name::new("CLI tool runtime"), CliToolRuntime(handle)));
    }
}

fn finish_errors(
    mut responder: CliResponder,
    errors: Query<(Entity, &CliToolRequest, &ToolDispatchError), Added<ToolDispatchError>>,
) {
    for (entity, request, error) in &errors {
        responder.fail(request.invocation, request.json, error.0.clone());
        responder.commands.entity(entity).despawn();
    }
}

fn start_commands(
    runtimes: Query<&CliToolRuntime>,
    wake: Res<CliWake>,
    requests: Query<
        (
            Entity,
            &CliToolRequest,
            Option<&ProcessAnchor>,
            &ToolCommand,
        ),
        Added<ToolCommand>,
    >,
    mut responder: CliResponder,
) {
    let Ok(runtime) = runtimes.single() else {
        return;
    };
    for (entity, request, anchor, result) in &requests {
        responder
            .commands
            .entity(entity)
            .remove::<(ToolInvocation, ToolCall, ToolCommand)>();
        let command = match result.0.clone() {
            Ok(command) => command,
            Err(message) => {
                responder.fail(request.invocation, request.json, message);
                responder.commands.entity(entity).despawn();
                continue;
            }
        };
        let anchor = anchor.map(|anchor| anchor.0);
        let profile = request.profile.clone();
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_ref().clone();
        drop(runtime.0.spawn(async move {
            let timeout = Duration::from_secs(65);
            let outcome = tokio::time::timeout(
                timeout,
                ServiceRpc::new(profile, timeout).command(command, anchor),
            )
            .await
            .map_err(|_| "vmux_service timed out waiting for command response".to_string())
            .and_then(|result| {
                result
                    .map_err(|error| error.to_string())
                    .and_then(CliOutcome::try_from)
            });
            let _ = sender.send(outcome);
            wake.0.unpark();
        }));
        responder
            .commands
            .entity(entity)
            .insert(CliToolTask(receiver));
    }
}

fn start_queries(
    runtimes: Query<&CliToolRuntime>,
    wake: Res<CliWake>,
    requests: Query<(Entity, &CliToolRequest, &ToolQuery), Added<ToolQuery>>,
    mut responder: CliResponder,
) {
    let Ok(runtime) = runtimes.single() else {
        return;
    };
    for (entity, request, result) in &requests {
        responder
            .commands
            .entity(entity)
            .remove::<(ToolInvocation, ToolCall, ToolQuery)>();
        let query = match result.0.clone() {
            Ok(query) => query,
            Err(message) => {
                responder.fail(request.invocation, request.json, message);
                responder.commands.entity(entity).despawn();
                continue;
            }
        };
        let out_path = request.out_path.clone();
        let profile = request.profile.clone();
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_ref().clone();
        drop(runtime.0.spawn(async move {
            let timeout = Duration::from_secs(65);
            let outcome =
                tokio::time::timeout(timeout, ServiceRpc::new(profile, timeout).query(query))
                    .await
                    .map_err(|_| "vmux_service timed out waiting for query response".to_string())
                    .and_then(|result| {
                        result
                            .map_err(|error| error.to_string())
                            .and_then(|response| CliOutcome::try_from((response, out_path)))
                    });
            let _ = sender.send(outcome);
            wake.0.unpark();
        }));
        responder
            .commands
            .entity(entity)
            .insert(CliToolTask(receiver));
    }
}

fn start_executions(
    runtimes: Query<&CliToolRuntime>,
    wake: Res<CliWake>,
    mut requests: Query<(Entity, &CliToolRequest, &mut McpExecution), Added<McpExecution>>,
    mut responder: CliResponder,
) {
    let Ok(runtime) = runtimes.single() else {
        return;
    };
    for (entity, request, mut execution) in &mut requests {
        responder
            .commands
            .entity(entity)
            .remove::<(ToolInvocation, ToolCall, McpExecution)>();
        let Some(future) = execution.0.get_mut().unwrap().take() else {
            responder.fail(
                request.invocation,
                request.json,
                "CLI tool execution missing future".to_string(),
            );
            responder.commands.entity(entity).despawn();
            continue;
        };
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_ref().clone();
        drop(runtime.0.spawn(async move {
            let outcome = match future.await {
                Ok(value) => {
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
                        Ok(CliOutcome {
                            text,
                            image: None,
                            command_ok,
                        })
                    }
                }
                Err(error) => Err(error),
            };
            let _ = sender.send(outcome);
            wake.0.unpark();
        }));
        responder
            .commands
            .entity(entity)
            .insert(CliToolTask(receiver));
    }
}

fn poll_tasks(
    mut responder: CliResponder,
    mut tasks: Query<(Entity, &CliToolRequest, &mut CliToolTask)>,
) {
    for (entity, request, mut task) in &mut tasks {
        let outcome = match task.0.try_recv() {
            Ok(outcome) => outcome,
            Err(oneshot::error::TryRecvError::Empty) => continue,
            Err(oneshot::error::TryRecvError::Closed) => {
                Err("CLI tool task stopped before producing a response".to_string())
            }
        };
        responder.commands.entity(entity).remove::<CliToolTask>();
        match outcome {
            Ok(outcome) => {
                responder.commands.entity(entity).insert(CliToolCompleted {
                    text: outcome.text,
                    image: outcome.image,
                    command_ok: outcome.command_ok,
                });
            }
            Err(error) => {
                responder.fail(request.invocation, request.json, error);
                responder.commands.entity(entity).despawn();
            }
        }
    }
}

fn emit_output(
    mut responder: CliResponder,
    outputs: Query<(Entity, &CliToolRequest, &CliRenderedOutput), Added<CliRenderedOutput>>,
) {
    for (entity, request, output) in &outputs {
        match &output.0 {
            Ok(rendered) => {
                if !rendered.is_empty() {
                    println!("{rendered}");
                }
                responder
                    .commands
                    .entity(request.invocation)
                    .insert(CliResult::default());
            }
            Err(error) => {
                responder.fail(request.invocation, request.json, error.clone());
            }
        }
        responder.commands.entity(entity).despawn();
    }
}
