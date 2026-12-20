use bevy_app::{App, Plugin, PreStartup, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use tokio::sync::oneshot;
use vmux_ecs::ProcessAnchor;
use vmux_ecs::cli::{CliResult, CliWake, CliWakeOps};
use vmux_mcp::protocol::McpExecution;
use vmux_tool::{
    CliEnvAnchor, CliRenderedOutput, CliResponder, CliToolCompleted, CliToolRequest, CliToolSet,
    ToolCall, ToolCommand, ToolDispatchError, ToolDispatchFlush, ToolInvocation, ToolQuery,
    ToolRegistryPlugin, ToolResolveSet,
};

use crate::driver::{CliIo, CliOutcome};

mod format;
mod route;

pub(crate) struct AgentCliPlugin;

impl Plugin for AgentCliPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<ToolRegistryPlugin>() {
            app.add_plugins(ToolRegistryPlugin);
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

#[derive(Component, Clone)]
struct CliToolRuntime(tokio::runtime::Handle);

#[derive(Component)]
struct CliToolTask(oneshot::Receiver<Result<CliOutcome, String>>);

fn spawn_runtime(world: &mut World) {
    world.insert_resource(CliEnvAnchor(CliIo::env_var("VMUX_ANCHOR")));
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
            let _ = sender.send(CliIo::send_command(command, anchor, profile).await);
            CliWakeOps(&wake).wake();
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
            let _ = sender.send(CliIo::send_query(query, out_path, profile).await);
            CliWakeOps(&wake).wake();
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
            let _ = sender.send(CliIo::run_mcp_execution(future).await);
            CliWakeOps(&wake).wake();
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
