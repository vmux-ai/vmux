use super::super::AgentCliSet;
use super::super::CliResponder;
use super::super::CliToolRequest;
use super::super::UiListFormat;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use vmux_api::protocol::{AgentListCommands, AgentRequest};
use vmux_ecs::ProcessAnchor;
use vmux_ecs::cli::CliInvocation;
use vmux_tool::{ToolCommandFallback, ToolQuery};

pub(super) struct InteractionRoutePlugin;

impl Plugin for InteractionRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (simulator_screenshot, ui_list, ui_invoke).in_set(AgentCliSet::Route),
        );
    }
}

#[vmux_feature::cli_command("agent.simulator.screenshot")]
#[derive(Component)]
struct SimulatorScreenshotCommand {
    out: Option<String>,
}

#[vmux_feature::cli_command("agent.ui.list")]
#[derive(Component)]
struct UiListCommand;

#[vmux_feature::cli_command("agent.ui")]
#[derive(Component)]
struct UiInvokeCommand {
    command_id: Option<String>,
    args: Option<String>,
}

fn simulator_screenshot(
    invocations: Query<
        (Entity, &CliInvocation, &SimulatorScreenshotCommand),
        Added<SimulatorScreenshotCommand>,
    >,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let request = responder.spawn_tool(
            entity,
            json,
            anchor,
            profile.clone(),
            "simulator_screenshot",
            Value::Object(Map::new()),
        );
        if let Some(out) = &command.out {
            responder.commands.entity(request).insert(CliToolRequest {
                invocation: entity,
                json,
                profile,
                out_path: Some(PathBuf::from(out)),
            });
        }
    }
}

fn ui_list(
    invocations: Query<(Entity, &CliInvocation), Added<UiListCommand>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut request = responder.commands.spawn((
            CliToolRequest {
                invocation: entity,
                json,
                profile,
                out_path: None,
            },
            UiListFormat,
            ToolQuery(AgentRequest::encode(&AgentListCommands)),
        ));
        if let Some(anchor) = anchor {
            request.insert(ProcessAnchor(anchor));
        }
    }
}

fn ui_invoke(
    invocations: Query<(Entity, &CliInvocation, &UiInvokeCommand), Added<UiInvokeCommand>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let Some(command_id) = command
            .command_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            responder.fail(
                entity,
                json,
                "missing UI command ID; run `vmux ui list` to inspect available commands".into(),
            );
            continue;
        };
        let parsed = match &command.args {
            Some(raw) => serde_json::from_str::<Value>(raw)
                .map_err(|error| format!("invalid --args JSON: {error}")),
            None => Ok(json!({})),
        };
        match parsed {
            Ok(arguments) => {
                let request =
                    responder.spawn_tool(entity, json, anchor, profile, command_id, arguments);
                responder
                    .commands
                    .entity(request)
                    .insert(ToolCommandFallback);
            }
            Err(error) => responder.fail(entity, json, error),
        }
    }
}
