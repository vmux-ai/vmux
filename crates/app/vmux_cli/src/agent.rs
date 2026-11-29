use std::path::PathBuf;

use bevy_app::{App, Plugin, PreStartup, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use tokio::sync::oneshot;
use vmux_api::protocol::{AgentListCommands, AgentRequest};
use vmux_ecs::cli::{CliInvocation, CliResult, CliWake};
use vmux_ecs::{HostShell, JsonArguments, ProcessAnchor};
use vmux_mcp::protocol::{McpExecution, McpRequest};
use vmux_tool::{
    ToolCall, ToolCommand, ToolCommandFallback, ToolDispatchError, ToolDispatchFlush,
    ToolInvocation, ToolQuery, ToolRegistryPlugin, ToolResolveSet,
};

use crate::driver::{CliIo, CliOutcome};
use format::{CliFormat, CliFormatter};
use spec::CliToolSpec;

mod format;
mod spec;

pub(crate) struct AgentCliPlugin;

impl Plugin for AgentCliPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<ToolRegistryPlugin>() {
            app.add_plugins(ToolRegistryPlugin);
        }
        app.configure_sets(
            Update,
            (
                AgentCliSet::Route.before(ToolResolveSet),
                AgentCliSet::Start.after(ToolDispatchFlush),
                AgentCliSet::Finish.after(AgentCliSet::Start),
            ),
        )
        .add_systems(PreStartup, spawn_runtime)
        .add_systems(
            Update,
            (route, bevy_ecs::schedule::ApplyDeferred)
                .chain()
                .in_set(AgentCliSet::Route),
        )
        .add_systems(
            Update,
            (
                finish_errors,
                start_commands,
                start_queries,
                start_executions,
            )
                .in_set(AgentCliSet::Start),
        )
        .add_systems(Update, poll_tasks.in_set(AgentCliSet::Finish));
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
enum AgentCliSet {
    Route,
    Start,
    Finish,
}

#[derive(Component, Clone)]
struct CliToolRuntime(tokio::runtime::Handle);

#[derive(Component)]
struct CliToolRequest {
    invocation: Entity,
    json: bool,
    format: CliFormat,
    out_path: Option<PathBuf>,
    settings_path: Option<String>,
}

#[derive(Component)]
struct CliToolTask(oneshot::Receiver<Result<CliOutcome, String>>);

#[derive(SystemParam)]
struct CliResponder<'w, 's> {
    commands: Commands<'w, 's>,
}

impl CliResponder<'_, '_> {
    fn fail(&mut self, invocation: Entity, json: bool, error: String) {
        if json {
            println!("{}", CliFormatter::error_json(&error));
            self.commands.entity(invocation).insert(CliResult(Ok(1)));
        } else {
            self.commands
                .entity(invocation)
                .insert(CliResult(Err(error)));
        }
    }
}

fn spawn_runtime(world: &mut World) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        world.spawn((Name::new("CLI tool runtime"), CliToolRuntime(handle)));
    }
}

fn route(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !CliToolSpec::handles(&invocation.command) {
            continue;
        }
        let json = invocation.flag("json");
        if let Some(profile) = invocation
            .value("profile")
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            CliIo::set_profile(profile);
        }
        let anchor = match CliToolSpec::resolve_anchor(invocation) {
            Ok(anchor) => anchor,
            Err(error) => {
                responder.fail(entity, json, error);
                continue;
            }
        };
        let spec = match CliToolSpec::from_invocation(invocation) {
            Ok(spec) => spec,
            Err(error) => {
                responder.fail(entity, json, error);
                continue;
            }
        };
        let mut request = responder.commands.spawn(CliToolRequest {
            invocation: entity,
            json,
            format: spec.format,
            out_path: spec.out_path,
            settings_path: spec.settings_path,
        });
        if let Some(anchor) = anchor {
            request.insert(ProcessAnchor(anchor));
        }
        if spec.list_ui_commands {
            request.insert(ToolQuery(AgentRequest::encode(&AgentListCommands)));
            continue;
        }
        request.insert((
            Name::new(spec.tool),
            JsonArguments(spec.arguments),
            ToolInvocation,
        ));
        if spec.command_fallback {
            request.insert(ToolCommandFallback);
        }
        if let Some(timeout) = spec.run_timeout {
            request.insert(McpRequest::new(timeout));
        }
        if let Some(shell) = spec.host_shell {
            request.insert(HostShell(shell));
        }
    }
}

fn finish_errors(
    mut responder: CliResponder,
    errors: Query<(Entity, &CliToolRequest, &ToolDispatchError), Added<ToolDispatchError>>,
) {
    for (entity, request, error) in &errors {
        responder.fail(
            request.invocation,
            request.json,
            error.message().to_string(),
        );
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
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_ref().clone();
        drop(runtime.0.spawn(async move {
            let _ = sender.send(CliIo::send_command(command, anchor).await);
            wake.wake();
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
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_ref().clone();
        drop(runtime.0.spawn(async move {
            let _ = sender.send(CliIo::send_query(query, out_path).await);
            wake.wake();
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
        let Some(future) = execution.take() else {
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
            wake.wake();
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
        match outcome.and_then(|outcome| {
            CliFormatter::render(
                &outcome,
                request.format,
                request.json,
                request.settings_path.as_deref(),
            )
        }) {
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
                responder.fail(request.invocation, request.json, error);
            }
        }
        responder.commands.entity(entity).despawn();
    }
}
