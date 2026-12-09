use super::super::AgentCliSet;
use super::super::CliResponder;
use super::super::RunFormat;
use crate::driver::CliIo;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::time::Duration;
use vmux_ecs::HostShell;
use vmux_ecs::cli::CliInvocation;
use vmux_mcp::protocol::McpRequest;
use vmux_tool::ToolCommandFallback;

pub(super) struct WorkspaceRoutePlugin;

impl Plugin for WorkspaceRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                browser,
                terminal,
                layout,
                layout_open_page,
                layout_open_file,
            )
                .in_set(AgentCliSet::Route),
        );
    }
}

fn browser(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !invocation.command.starts_with("agent.browser.") {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        let tool = match invocation.command.as_str() {
            "agent.browser.navigate" => {
                let Some(url) = vmux_ecs::cli::CliInvocationOps(invocation).value("url") else {
                    responder.fail(entity, json, "missing required argument: url".into());
                    continue;
                };
                args.insert("url".into(), url.into());
                if let Some(pane) = vmux_ecs::cli::CliInvocationOps(invocation).value("pane") {
                    args.insert("pane".into(), pane.into());
                }
                "browser_navigate"
            }
            "agent.browser.snapshot" => {
                if let Some(target) = vmux_ecs::cli::CliInvocationOps(invocation).value("target") {
                    args.insert("target".into(), target.into());
                }
                "browser_snapshot"
            }
            "agent.browser.scroll" => {
                if let Some(to) = vmux_ecs::cli::CliInvocationOps(invocation).value("to") {
                    args.insert("to".into(), to.into());
                }
                if let Some(delta) = vmux_ecs::cli::CliInvocationOps(invocation).value("delta") {
                    match delta.parse::<i32>() {
                        Ok(parsed) => {
                            args.insert("delta".into(), json!(parsed));
                        }
                        Err(_) => {
                            responder.fail(entity, json, format!("invalid --delta value: {delta}"));
                            continue;
                        }
                    }
                }
                if let Some(target) = vmux_ecs::cli::CliInvocationOps(invocation).value("target") {
                    args.insert("target".into(), target.into());
                }
                "browser_scroll"
            }
            "agent.browser.back" => {
                if let Some(pane) = vmux_ecs::cli::CliInvocationOps(invocation).value("pane") {
                    args.insert("pane".into(), pane.into());
                }
                "browser_go_back"
            }
            "agent.browser.forward" => {
                if let Some(pane) = vmux_ecs::cli::CliInvocationOps(invocation).value("pane") {
                    args.insert("pane".into(), pane.into());
                }
                "browser_go_forward"
            }
            "agent.browser.history" => {
                let Some(query) = vmux_ecs::cli::CliInvocationOps(invocation).value("query") else {
                    responder.fail(entity, json, "missing required argument: query".into());
                    continue;
                };
                args.insert("query".into(), query.into());
                if let Some(limit) = vmux_ecs::cli::CliInvocationOps(invocation).value("limit") {
                    match limit.parse::<u64>() {
                        Ok(parsed) => {
                            args.insert("limit".into(), json!(parsed));
                        }
                        Err(_) => {
                            responder.fail(entity, json, format!("invalid --limit value: {limit}"));
                            continue;
                        }
                    }
                }
                "browser_history_search"
            }
            "agent.browser.install_extension" => {
                let Some(source) = vmux_ecs::cli::CliInvocationOps(invocation).value("source")
                else {
                    responder.fail(entity, json, "missing required argument: source".into());
                    continue;
                };
                args.insert("source".into(), source.into());
                "browser_install_extension"
            }
            other => {
                responder.fail(entity, json, format!("unknown browser subcommand: {other}"));
                continue;
            }
        };
        responder.spawn_tool(entity, json, anchor, profile, tool, Value::Object(args));
    }
}

fn terminal(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !invocation.command.starts_with("agent.terminal.") {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.terminal.run" => {
                let Some(command) = vmux_ecs::cli::CliInvocationOps(invocation).value("command")
                else {
                    responder.fail(entity, json, "missing required argument: command".into());
                    continue;
                };
                args.insert("command".into(), command.into());
                for key in ["shell", "terminal", "mode", "direction", "beside"] {
                    if let Some(value) = vmux_ecs::cli::CliInvocationOps(invocation).value(key) {
                        args.insert(key.into(), value.into());
                    }
                }
                if vmux_ecs::cli::CliInvocationOps(invocation).flag("focus") {
                    args.insert("focus".into(), json!(true));
                }
                let timeout = match vmux_ecs::cli::CliInvocationOps(invocation).value("timeout") {
                    Some(raw) => match raw.parse::<u64>() {
                        Ok(secs) => secs,
                        Err(_) => {
                            responder.fail(entity, json, format!("invalid --timeout value: {raw}"));
                            continue;
                        }
                    },
                    None => 600,
                };
                let request = responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile.clone(),
                    "run",
                    Value::Object(args),
                );
                responder.commands.entity(request).insert((
                    RunFormat,
                    McpRequest {
                        run_block_timeout: Duration::from_secs(timeout),
                        profile,
                    },
                    HostShell(CliIo::env_var("SHELL").unwrap_or_default()),
                ));
            }
            "agent.terminal.read" => {
                let Some(terminal) = vmux_ecs::cli::CliInvocationOps(invocation).value("terminal")
                else {
                    responder.fail(entity, json, "missing required argument: terminal".into());
                    continue;
                };
                args.insert("terminal".into(), terminal.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "read_terminal",
                    Value::Object(args),
                );
            }
            "agent.terminal.send" => {
                let Some(text) = vmux_ecs::cli::CliInvocationOps(invocation).value("text") else {
                    responder.fail(entity, json, "missing required argument: text".into());
                    continue;
                };
                args.insert("text".into(), text.into());
                if let Some(terminal) =
                    vmux_ecs::cli::CliInvocationOps(invocation).value("terminal")
                {
                    args.insert("terminal".into(), terminal.into());
                }
                if vmux_ecs::cli::CliInvocationOps(invocation).flag("enter") {
                    args.insert("enter".into(), json!(true));
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "terminal_send",
                    Value::Object(args),
                );
            }
            other => responder.fail(
                entity,
                json,
                format!("unknown terminal subcommand: {other}"),
            ),
        }
    }
}

fn layout(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !matches!(
            invocation.command.as_str(),
            "agent.layout.read" | "agent.layout.update" | "agent.layout.select_tab"
        ) {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.layout.read" => {
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "read_layout",
                    Value::Object(args),
                );
            }
            "agent.layout.update" => {
                let raw =
                    if let Some(file) = vmux_ecs::cli::CliInvocationOps(invocation).value("file") {
                        CliIo::read_file(file)
                    } else if let Some(value) =
                        vmux_ecs::cli::CliInvocationOps(invocation).value("payload")
                        && value != "-"
                    {
                        Ok(value.to_string())
                    } else {
                        CliIo::read_stdin()
                    };
                let parsed = raw.and_then(|text| {
                    serde_json::from_str::<Value>(&text)
                        .map_err(|error| format!("invalid layout JSON: {error}"))
                });
                match parsed {
                    Ok(payload) => {
                        responder.spawn_tool(
                            entity,
                            json,
                            anchor,
                            profile,
                            "update_layout",
                            payload,
                        );
                    }
                    Err(error) => responder.fail(entity, json, error),
                }
            }
            "agent.layout.select_tab" => {
                let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation).value("index") else {
                    responder.fail(entity, json, "missing required argument: index".into());
                    continue;
                };
                match raw.parse::<u8>() {
                    Ok(index) => {
                        args.insert("index".into(), json!(index));
                        responder.spawn_tool(
                            entity,
                            json,
                            anchor,
                            profile,
                            "select_tab",
                            Value::Object(args),
                        );
                    }
                    Err(_) => responder.fail(entity, json, format!("invalid tab index: {raw}")),
                }
            }
            _ => {}
        }
    }
}

fn layout_open_file(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.layout.open_file" {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation).value("path") else {
            responder.fail(entity, json, "missing required argument: path".into());
            continue;
        };
        let path = match CliIo::absolute_path(raw) {
            Ok(path) => path,
            Err(error) => {
                responder.fail(entity, json, error);
                continue;
            }
        };
        let mut args = Map::new();
        args.insert("path".into(), path.into());
        if let Some(direction) = vmux_ecs::cli::CliInvocationOps(invocation).value("direction") {
            args.insert("direction".into(), direction.into());
        }
        if vmux_ecs::cli::CliInvocationOps(invocation).flag("focus") {
            args.insert("focus".into(), json!(true));
        }
        let request = responder.spawn_tool(
            entity,
            json,
            anchor,
            profile.clone(),
            "open_file",
            Value::Object(args),
        );
        responder.commands.entity(request).insert(McpRequest {
            run_block_timeout: Duration::from_secs(30),
            profile,
        });
    }
}

fn layout_open_page(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.layout.open_page" {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        let target = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("target")
            .unwrap_or("auto");
        let direction = vmux_ecs::cli::CliInvocationOps(invocation).value("direction");
        let focus = vmux_ecs::cli::CliInvocationOps(invocation).flag("focus");
        if target == "auto" {
            let Some(url) = vmux_ecs::cli::CliInvocationOps(invocation)
                .value("url")
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                responder.fail(entity, json, "URL is required when --in is auto".into());
                continue;
            };
            args.insert("url".into(), url.into());
            if let Some(direction) = direction {
                args.insert("direction".into(), direction.into());
            }
            if focus {
                args.insert("focus".into(), json!(true));
            }
            responder.spawn_tool(
                entity,
                json,
                anchor,
                profile,
                "open_page",
                Value::Object(args),
            );
            continue;
        }
        if direction.is_some() || focus {
            responder.fail(
                entity,
                json,
                format!(
                    "--direction and --focus are only supported with --in auto (got --in {target})"
                ),
            );
            continue;
        }
        let command_id = match target {
            "place" => "open_in_place",
            "stack" => "open_in_new_stack",
            "tab" => "open_in_new_tab",
            "space" => "open_in_new_space",
            other => {
                responder.fail(entity, json, format!("unknown --in target: {other}"));
                continue;
            }
        };
        if let Some(url) = vmux_ecs::cli::CliInvocationOps(invocation).value("url") {
            args.insert("url".into(), url.into());
        }
        let request = responder.spawn_tool(
            entity,
            json,
            anchor,
            profile,
            command_id,
            Value::Object(args),
        );
        responder
            .commands
            .entity(request)
            .insert(ToolCommandFallback);
    }
}
