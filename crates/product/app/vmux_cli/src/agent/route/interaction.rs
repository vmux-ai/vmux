use super::super::AgentCliSet;
use super::super::CliResponder;
use super::super::CliToolRequest;
use super::super::UiListFormat;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Value, json};
use vmux_api::protocol::{AgentListCommands, AgentRequest};
use vmux_app::command::cli_commands::{AgentUi, AgentUiList};
use vmux_app::session::cli_commands::AgentAsk;
use vmux_ecs::ProcessAnchor;
use vmux_ecs::cli::CliInvocation;
use vmux_tool::{ToolCommandFallback, ToolQuery};

pub(super) struct InteractionCliPlugin;

impl Plugin for InteractionCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (ask, list_ui_commands, invoke_ui_command).in_set(AgentCliSet::Route),
        );
    }
}

fn ask(
    invocations: Query<(Entity, &CliInvocation, &AgentAsk), Added<AgentAsk>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        responder.spawn_tool(
            entity,
            json,
            anchor,
            profile,
            "request_user_choice",
            json!({ "question": command.question, "options": command.options }),
        );
    }
}

fn list_ui_commands(
    invocations: Query<(Entity, &CliInvocation), Added<AgentUiList>>,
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

fn invoke_ui_command(
    invocations: Query<(Entity, &CliInvocation, &AgentUi), Added<AgentUi>>,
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
