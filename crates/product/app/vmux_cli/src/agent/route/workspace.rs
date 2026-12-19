use super::super::AgentCliSet;
use super::super::CliResponder;
use super::super::RunFormat;
use crate::driver::CliIo;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Map, Value, json};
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
                terminal_run,
                layout_update,
                layout_open_file,
                layout_open_page,
            )
                .in_set(AgentCliSet::Route),
        );
    }
}

#[vmux_feature::cli_command("agent.terminal.run")]
#[derive(Component)]
struct TerminalRunCommand {
    command: String,
    shell: Option<String>,
    terminal: Option<String>,
    mode: Option<String>,
    direction: Option<String>,
    beside: Option<String>,
    focus: bool,
    timeout: Option<u64>,
}

#[vmux_feature::cli_command("agent.layout.update")]
#[derive(Component)]
struct LayoutUpdateCommand {
    payload: Option<String>,
    file: Option<String>,
}

#[vmux_feature::cli_command("agent.layout.open_file")]
#[derive(Component)]
struct LayoutOpenFileCommand {
    path: String,
    direction: Option<String>,
    focus: bool,
}

#[vmux_feature::cli_command("agent.layout.open_page")]
#[derive(Component)]
struct LayoutOpenPageCommand {
    url: Option<String>,
    target: Option<String>,
    direction: Option<String>,
    focus: bool,
}

fn terminal_run(
    invocations: Query<(Entity, &CliInvocation, &TerminalRunCommand), Added<TerminalRunCommand>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        args.insert("command".into(), command.command.clone().into());
        for (key, value) in [
            ("shell", &command.shell),
            ("terminal", &command.terminal),
            ("mode", &command.mode),
            ("direction", &command.direction),
            ("beside", &command.beside),
        ] {
            if let Some(value) = value {
                args.insert(key.into(), value.clone().into());
            }
        }
        if command.focus {
            args.insert("focus".into(), json!(true));
        }
        let timeout = command.timeout.unwrap_or(600);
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
}

fn layout_update(
    invocations: Query<(Entity, &CliInvocation, &LayoutUpdateCommand), Added<LayoutUpdateCommand>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let raw = if let Some(file) = &command.file {
            CliIo::read_file(file)
        } else if let Some(value) = &command.payload
            && value != "-"
        {
            Ok(value.clone())
        } else {
            CliIo::read_stdin()
        };
        let parsed = raw.and_then(|text| {
            serde_json::from_str::<Value>(&text)
                .map_err(|error| format!("invalid layout JSON: {error}"))
        });
        match parsed {
            Ok(payload) => {
                responder.spawn_tool(entity, json, anchor, profile, "update_layout", payload);
            }
            Err(error) => responder.fail(entity, json, error),
        }
    }
}

fn layout_open_file(
    invocations: Query<
        (Entity, &CliInvocation, &LayoutOpenFileCommand),
        Added<LayoutOpenFileCommand>,
    >,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let path = match CliIo::absolute_path(&command.path) {
            Ok(path) => path,
            Err(error) => {
                responder.fail(entity, json, error);
                continue;
            }
        };
        let mut args = Map::new();
        args.insert("path".into(), path.into());
        if let Some(direction) = &command.direction {
            args.insert("direction".into(), direction.clone().into());
        }
        if command.focus {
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
    invocations: Query<
        (Entity, &CliInvocation, &LayoutOpenPageCommand),
        Added<LayoutOpenPageCommand>,
    >,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        let target = command.target.as_deref().unwrap_or("auto");
        if target == "auto" {
            let Some(url) = command
                .url
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                responder.fail(entity, json, "URL is required when --in is auto".into());
                continue;
            };
            args.insert("url".into(), url.into());
            if let Some(direction) = &command.direction {
                args.insert("direction".into(), direction.clone().into());
            }
            if command.focus {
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
        if command.direction.is_some() || command.focus {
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
        if let Some(url) = &command.url {
            args.insert("url".into(), url.clone().into());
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
