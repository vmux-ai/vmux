use super::super::AgentCliSet;
use super::super::CliResponder;
use super::super::CliToolRequest;
use super::super::UiListFormat;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::path::PathBuf;
use vmux_api::protocol::AgentListCommands;
use vmux_api::protocol::AgentRequest;
use vmux_ecs::ProcessAnchor;
use vmux_ecs::cli::CliInvocation;
use vmux_tool::ToolCommandFallback;
use vmux_tool::ToolQuery;

pub(super) struct InteractionRoutePlugin;

impl Plugin for InteractionRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                simulator_pointer,
                simulator_swipe,
                simulator_input,
                ui_and_misc,
            )
                .in_set(AgentCliSet::Route),
        );
    }
}

fn simulator_pointer(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !matches!(
            invocation.command.as_str(),
            "agent.simulator.screenshot" | "agent.simulator.tap"
        ) {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.simulator.screenshot" => {
                let request = responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile.clone(),
                    "simulator_screenshot",
                    Value::Object(args),
                );
                if let Some(out) = vmux_ecs::cli::CliInvocationOps(invocation).value("out") {
                    responder.commands.entity(request).insert(CliToolRequest {
                        invocation: entity,
                        json,
                        profile,
                        out_path: Some(PathBuf::from(out)),
                    });
                }
            }
            "agent.simulator.tap" => {
                let (Some(x), Some(y)) = (
                    vmux_ecs::cli::CliInvocationOps(invocation).value("x"),
                    vmux_ecs::cli::CliInvocationOps(invocation).value("y"),
                ) else {
                    responder.fail(entity, json, "missing required coordinates".into());
                    continue;
                };
                let (Ok(x), Ok(y)) = (x.parse::<u32>(), y.parse::<u32>()) else {
                    responder.fail(entity, json, format!("invalid coordinates: {x}, {y}"));
                    continue;
                };
                args.insert("x".into(), json!(x));
                args.insert("y".into(), json!(y));
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "simulator_tap",
                    Value::Object(args),
                );
            }
            _ => {}
        }
    }
}

fn simulator_swipe(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.simulator.swipe" {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        let mut valid = true;
        for key in ["start_x", "start_y", "end_x", "end_y"] {
            let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation).value(key) else {
                responder.fail(entity, json, format!("missing required argument: {key}"));
                valid = false;
                break;
            };
            match raw.parse::<u32>() {
                Ok(value) => {
                    args.insert(key.into(), json!(value));
                }
                Err(_) => {
                    responder.fail(entity, json, format!("invalid {key} coordinate: {raw}"));
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            continue;
        }
        if let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation).value("duration_ms") {
            match raw.parse::<u64>() {
                Ok(ms) => {
                    args.insert("duration_ms".into(), json!(ms));
                }
                Err(_) => {
                    responder.fail(entity, json, format!("invalid --duration-ms value: {raw}"));
                    continue;
                }
            }
        }
        responder.spawn_tool(
            entity,
            json,
            anchor,
            profile,
            "simulator_swipe",
            Value::Object(args),
        );
    }
}

fn simulator_input(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !matches!(
            invocation.command.as_str(),
            "agent.simulator.type" | "agent.simulator.key" | "agent.simulator.button"
        ) {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.simulator.type" => {
                let Some(text) = vmux_ecs::cli::CliInvocationOps(invocation).value("text") else {
                    responder.fail(entity, json, "missing required argument: text".into());
                    continue;
                };
                args.insert("text".into(), text.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "simulator_type",
                    Value::Object(args),
                );
            }
            "agent.simulator.key" => {
                let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation).value("keycode") else {
                    responder.fail(entity, json, "missing required argument: keycode".into());
                    continue;
                };
                match raw.parse::<u8>() {
                    Ok(keycode) => {
                        args.insert("keycode".into(), json!(keycode));
                        responder.spawn_tool(
                            entity,
                            json,
                            anchor,
                            profile,
                            "simulator_key",
                            Value::Object(args),
                        );
                    }
                    Err(_) => {
                        responder.fail(entity, json, format!("invalid keycode (0-255): {raw}"))
                    }
                }
            }
            "agent.simulator.button" => {
                let Some(button) = vmux_ecs::cli::CliInvocationOps(invocation).value("button")
                else {
                    responder.fail(entity, json, "missing required argument: button".into());
                    continue;
                };
                args.insert("button".into(), button.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "simulator_button",
                    Value::Object(args),
                );
            }
            _ => {}
        }
    }
}

fn ui_and_misc(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !matches!(
            invocation.command.as_str(),
            "agent.ui" | "agent.ui.list" | "agent.notify" | "agent.profile.rename"
        ) {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.ui.list" => {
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
            "agent.ui" => {
                let Some(command_id) = vmux_ecs::cli::CliInvocationOps(invocation)
                    .value("command_id")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                else {
                    responder.fail(
                        entity,
                        json,
                        "missing UI command ID; run `vmux ui list` to inspect available commands"
                            .into(),
                    );
                    continue;
                };
                let parsed = match vmux_ecs::cli::CliInvocationOps(invocation).value("args") {
                    Some(raw) => serde_json::from_str::<Value>(raw)
                        .map_err(|error| format!("invalid --args JSON: {error}")),
                    None => Ok(json!({})),
                };
                match parsed {
                    Ok(arguments) => {
                        let request = responder
                            .spawn_tool(entity, json, anchor, profile, command_id, arguments);
                        responder
                            .commands
                            .entity(request)
                            .insert(ToolCommandFallback);
                    }
                    Err(error) => responder.fail(entity, json, error),
                }
            }
            "agent.notify" => {
                for key in ["title", "body"] {
                    if let Some(value) = vmux_ecs::cli::CliInvocationOps(invocation).value(key) {
                        args.insert(key.into(), value.into());
                    }
                }
                responder.spawn_tool(entity, json, anchor, profile, "notify", Value::Object(args));
            }
            "agent.profile.rename" => {
                let Some(name) = vmux_ecs::cli::CliInvocationOps(invocation).value("name") else {
                    responder.fail(entity, json, "missing required argument: name".into());
                    continue;
                };
                args.insert("name".into(), name.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "rename_profile",
                    Value::Object(args),
                );
            }
            _ => {}
        }
    }
}
