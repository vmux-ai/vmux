use std::path::PathBuf;

use bevy_app::{App, Plugin, PreStartup, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use vmux_api::protocol::ProcessId;
use vmux_ecs::cli::{CliInvocation, CliResult, CliWake, CliWakeOps};
use vmux_ecs::{JsonArguments, ProcessAnchor};
use vmux_mcp::protocol::McpExecution;
use vmux_tool::{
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
                AgentCliSet::Decode.before(AgentCliSet::DecodeFlush),
                AgentCliSet::DecodeFlush.before(AgentCliSet::Route),
                AgentCliSet::Route.before(ToolResolveSet),
                AgentCliSet::RouteFlush
                    .after(AgentCliSet::Route)
                    .before(ToolResolveSet),
                AgentCliSet::Start.after(ToolDispatchFlush),
                AgentCliSet::Poll.after(AgentCliSet::Start),
                AgentCliSet::PollFlush.after(AgentCliSet::Poll),
                AgentCliSet::Format.after(AgentCliSet::PollFlush),
                AgentCliSet::FormatFlush.after(AgentCliSet::Format),
                AgentCliSet::Finish.after(AgentCliSet::FormatFlush),
            ),
        )
        .add_plugins((route::RoutePlugin, format::FormatPlugin))
        .add_systems(PreStartup, spawn_runtime)
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(AgentCliSet::RouteFlush),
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
        .add_systems(Update, poll_tasks.in_set(AgentCliSet::Poll))
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(AgentCliSet::PollFlush),
        )
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(AgentCliSet::FormatFlush),
        )
        .add_systems(Update, emit_output.in_set(AgentCliSet::Finish));
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
pub(super) enum AgentCliSet {
    Decode,
    DecodeFlush,
    Route,
    RouteFlush,
    Start,
    Poll,
    PollFlush,
    Format,
    FormatFlush,
    Finish,
}

#[derive(Component, Clone)]
struct CliToolRuntime(tokio::runtime::Handle);

#[derive(Component)]
pub(super) struct CliToolRequest {
    pub(super) invocation: Entity,
    pub(super) json: bool,
    pub(super) profile: Option<String>,
    pub(super) out_path: Option<PathBuf>,
}

#[derive(Component)]
struct CliToolTask(oneshot::Receiver<Result<CliOutcome, String>>);

#[derive(Component)]
pub(super) struct CliToolCompleted(pub(super) CliOutcome);

#[derive(Component)]
pub(super) struct CliRenderedOutput(pub(super) Result<String, String>);

#[derive(Component)]
pub(super) struct SpaceListFormat;

#[derive(Component)]
pub(super) struct BookmarkListFormat;

#[derive(Component)]
pub(super) struct UiListFormat;

#[derive(Component)]
pub(super) struct RunFormat;

#[derive(Component)]
pub(super) struct SettingsFormat(pub(super) Option<String>);

#[derive(SystemParam)]
pub(super) struct CliResponder<'w, 's> {
    pub(super) commands: Commands<'w, 's>,
}

impl CliResponder<'_, '_> {
    pub(super) fn fail(&mut self, invocation: Entity, json: bool, error: String) {
        if json {
            println!("{}", json!({ "ok": false, "error": error }));
            self.commands.entity(invocation).insert(CliResult(Ok(1)));
        } else {
            self.commands
                .entity(invocation)
                .insert(CliResult(Err(error)));
        }
    }

    pub(super) fn prepare(
        &mut self,
        invocation_entity: Entity,
        invocation: &CliInvocation,
    ) -> Option<(bool, Option<ProcessId>, Option<String>)> {
        let json = vmux_ecs::cli::CliInvocationOps(invocation).flag("json");
        let profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("profile")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let raw_anchor = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("anchor")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .or_else(|| CliIo::env_var("VMUX_ANCHOR"));
        let anchor = match raw_anchor {
            Some(value) => match value.parse::<ProcessId>() {
                Ok(parsed) => Some(parsed),
                Err(_) => {
                    self.fail(
                        invocation_entity,
                        json,
                        format!("invalid anchor process ID: {value}"),
                    );
                    return None;
                }
            },
            None => None,
        };
        Some((json, anchor, profile))
    }

    pub(super) fn spawn_tool(
        &mut self,
        invocation: Entity,
        json: bool,
        anchor: Option<ProcessId>,
        profile: Option<String>,
        tool: &str,
        arguments: Value,
    ) -> Entity {
        let mut request = self.commands.spawn((
            CliToolRequest {
                invocation,
                json,
                profile,
                out_path: None,
            },
            Name::new(tool.to_string()),
            JsonArguments(arguments),
            ToolInvocation,
        ));
        if let Some(anchor) = anchor {
            request.insert(ProcessAnchor(anchor));
        }
        request.id()
    }
}

fn spawn_runtime(world: &mut World) {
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
                responder
                    .commands
                    .entity(entity)
                    .insert(CliToolCompleted(outcome));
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
