use std::path::PathBuf;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Map, Value, json};
use vmux_api::protocol::{AgentListCommands, AgentRequest};
use vmux_ecs::cli::CliInvocation;
use vmux_ecs::{HostShell, ProcessAnchor};
use vmux_mcp::protocol::McpRequest;
use vmux_tool::{ToolCommandFallback, ToolQuery};

use super::{
    AgentCliSet, BookmarkListFormat, CliResponder, CliToolRequest, RunFormat, SettingsFormat,
    SpaceListFormat, UiListFormat,
};
use crate::driver::CliIo;

pub(super) struct RoutePlugin;

impl Plugin for RoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                browser,
                terminal,
                layout,
                layout_open_page,
                layout_open_file,
                project,
                ask,
                knowledge_read,
                knowledge_write,
                space,
                bookmark,
                bookmark_pin,
                settings_and_vault,
                capture,
                simulator_pointer,
                simulator_swipe,
                simulator_input,
                ui_and_misc,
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
                let Some(url) = invocation.value("url") else {
                    responder.fail(entity, json, "missing required argument: url".into());
                    continue;
                };
                args.insert("url".into(), url.into());
                if let Some(pane) = invocation.value("pane") {
                    args.insert("pane".into(), pane.into());
                }
                "browser_navigate"
            }
            "agent.browser.snapshot" => {
                if let Some(target) = invocation.value("target") {
                    args.insert("target".into(), target.into());
                }
                "browser_snapshot"
            }
            "agent.browser.scroll" => {
                if let Some(to) = invocation.value("to") {
                    args.insert("to".into(), to.into());
                }
                if let Some(delta) = invocation.value("delta") {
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
                if let Some(target) = invocation.value("target") {
                    args.insert("target".into(), target.into());
                }
                "browser_scroll"
            }
            "agent.browser.back" => {
                if let Some(pane) = invocation.value("pane") {
                    args.insert("pane".into(), pane.into());
                }
                "browser_go_back"
            }
            "agent.browser.forward" => {
                if let Some(pane) = invocation.value("pane") {
                    args.insert("pane".into(), pane.into());
                }
                "browser_go_forward"
            }
            "agent.browser.history" => {
                let Some(query) = invocation.value("query") else {
                    responder.fail(entity, json, "missing required argument: query".into());
                    continue;
                };
                args.insert("query".into(), query.into());
                if let Some(limit) = invocation.value("limit") {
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
                let Some(source) = invocation.value("source") else {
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
                let Some(command) = invocation.value("command") else {
                    responder.fail(entity, json, "missing required argument: command".into());
                    continue;
                };
                args.insert("command".into(), command.into());
                for key in ["shell", "terminal", "mode", "direction", "beside"] {
                    if let Some(value) = invocation.value(key) {
                        args.insert(key.into(), value.into());
                    }
                }
                if invocation.flag("focus") {
                    args.insert("focus".into(), json!(true));
                }
                let timeout = match invocation.value("timeout") {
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
                    McpRequest::new(Duration::from_secs(timeout)).with_profile(profile),
                    HostShell(CliIo::env_var("SHELL").unwrap_or_default()),
                ));
            }
            "agent.terminal.read" => {
                let Some(terminal) = invocation.value("terminal") else {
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
                let Some(text) = invocation.value("text") else {
                    responder.fail(entity, json, "missing required argument: text".into());
                    continue;
                };
                args.insert("text".into(), text.into());
                if let Some(terminal) = invocation.value("terminal") {
                    args.insert("terminal".into(), terminal.into());
                }
                if invocation.flag("enter") {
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
                let raw = if let Some(file) = invocation.value("file") {
                    CliIo::read_file(file)
                } else if let Some(value) = invocation.value("payload")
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
                let Some(raw) = invocation.value("index") else {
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
        let Some(raw) = invocation.value("path") else {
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
        if let Some(direction) = invocation.value("direction") {
            args.insert("direction".into(), direction.into());
        }
        if invocation.flag("focus") {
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
        responder
            .commands
            .entity(request)
            .insert(McpRequest::new(Duration::from_secs(30)).with_profile(profile));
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
        let target = invocation.value("target").unwrap_or("auto");
        let direction = invocation.value("direction");
        let focus = invocation.flag("focus");
        if target == "auto" {
            let Some(url) = invocation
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
        if let Some(url) = invocation.value("url") {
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

fn project(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !invocation.command.starts_with("agent.project.") {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.project.select" => {
                if let Some(raw) = invocation
                    .value("path")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    match CliIo::absolute_path(raw) {
                        Ok(path) => {
                            args.insert("path".into(), path.into());
                        }
                        Err(error) => {
                            responder.fail(entity, json, error);
                            continue;
                        }
                    }
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "select_project",
                    Value::Object(args),
                );
            }
            "agent.project.worktree" => {
                for key in ["branch", "task"] {
                    if let Some(value) = invocation.value(key) {
                        args.insert(key.into(), value.into());
                    }
                }
                if let Some(raw) = invocation
                    .value("path")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    match CliIo::absolute_path(raw) {
                        Ok(path) => {
                            args.insert("path".into(), path.into());
                        }
                        Err(error) => {
                            responder.fail(entity, json, error);
                            continue;
                        }
                    }
                }
                if invocation.flag("create") {
                    args.insert("create".into(), json!(true));
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "create_worktree",
                    Value::Object(args),
                );
            }
            other => responder.fail(entity, json, format!("unknown project subcommand: {other}")),
        }
    }
}

fn ask(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.ask" {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let Some(question) = invocation.value("question") else {
            responder.fail(entity, json, "missing required argument: question".into());
            continue;
        };
        let options = invocation
            .values("options")
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        responder.spawn_tool(
            entity,
            json,
            anchor,
            profile,
            "request_user_choice",
            json!({ "question": question, "options": options }),
        );
    }
}

fn knowledge_read(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !matches!(
            invocation.command.as_str(),
            "agent.knowledge.search" | "agent.knowledge.read"
        ) {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.knowledge.search" => {
                let Some(query) = invocation.value("query") else {
                    responder.fail(entity, json, "missing required argument: query".into());
                    continue;
                };
                args.insert("query".into(), query.into());
                if let Some(raw) = invocation.value("limit") {
                    match raw.parse::<u64>() {
                        Ok(limit) => {
                            args.insert("limit".into(), json!(limit));
                        }
                        Err(_) => {
                            responder.fail(entity, json, format!("invalid --limit value: {raw}"));
                            continue;
                        }
                    }
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "search_knowledge",
                    Value::Object(args),
                );
            }
            "agent.knowledge.read" => {
                let Some(path) = invocation.value("path") else {
                    responder.fail(entity, json, "missing required argument: path".into());
                    continue;
                };
                args.insert("path".into(), path.into());
                let mut valid = true;
                for key in ["line", "limit"] {
                    if let Some(raw) = invocation.value(key) {
                        match raw.parse::<u64>() {
                            Ok(parsed) => {
                                args.insert(key.into(), json!(parsed));
                            }
                            Err(_) => {
                                responder.fail(
                                    entity,
                                    json,
                                    format!("invalid --{key} value: {raw}"),
                                );
                                valid = false;
                                break;
                            }
                        }
                    }
                }
                if valid {
                    responder.spawn_tool(
                        entity,
                        json,
                        anchor,
                        profile,
                        "read_knowledge",
                        Value::Object(args),
                    );
                }
            }
            _ => {}
        }
    }
}

fn knowledge_write(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.knowledge.write" {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let Some(title) = invocation.value("title") else {
            responder.fail(entity, json, "missing required argument: title".into());
            continue;
        };
        let content = if let Some(file) = invocation.value("file") {
            CliIo::read_file(file)
        } else if let Some(value) = invocation.value("content")
            && value != "-"
        {
            Ok(value.to_string())
        } else {
            CliIo::read_stdin()
        };
        match content {
            Ok(content) => {
                let mut args = Map::new();
                args.insert("title".into(), title.into());
                args.insert("content".into(), content.into());
                if let Some(path) = invocation.value("path") {
                    args.insert("path".into(), path.into());
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "write_knowledge",
                    Value::Object(args),
                );
            }
            Err(error) => responder.fail(entity, json, error),
        }
    }
}

fn space(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !invocation.command.starts_with("agent.space.") {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.space.list" => {
                let request = responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "list_spaces",
                    Value::Object(args),
                );
                responder.commands.entity(request).insert(SpaceListFormat);
            }
            "agent.space.create" => {
                if let Some(name) = invocation.value("name") {
                    args.insert("name".into(), name.into());
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "create_space",
                    Value::Object(args),
                );
            }
            "agent.space.rename" => {
                let (Some(space_id), Some(name)) =
                    (invocation.value("space_id"), invocation.value("name"))
                else {
                    responder.fail(entity, json, "missing required arguments".into());
                    continue;
                };
                args.insert("space_id".into(), space_id.into());
                args.insert("name".into(), name.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "rename_space",
                    Value::Object(args),
                );
            }
            "agent.space.delete" => {
                let Some(space_id) = invocation.value("space_id") else {
                    responder.fail(entity, json, "missing required argument: space_id".into());
                    continue;
                };
                args.insert("space_id".into(), space_id.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "delete_space",
                    Value::Object(args),
                );
            }
            other => responder.fail(entity, json, format!("unknown space subcommand: {other}")),
        }
    }
}

fn bookmark(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !invocation.command.starts_with("agent.bookmark.")
            || invocation.command == "agent.bookmark.pin"
        {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.bookmark.list" => {
                let request = responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "bookmark_list",
                    Value::Object(args),
                );
                responder
                    .commands
                    .entity(request)
                    .insert(BookmarkListFormat);
            }
            "agent.bookmark.add" => {
                let Some(url) = invocation.value("url") else {
                    responder.fail(entity, json, "missing required argument: url".into());
                    continue;
                };
                args.insert("url".into(), url.into());
                for key in ["title", "favicon_url", "folder"] {
                    if let Some(value) = invocation.value(key) {
                        args.insert(key.into(), value.into());
                    }
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "bookmark_add",
                    Value::Object(args),
                );
            }
            "agent.bookmark.remove" => {
                let Some(uuid) = invocation.value("uuid") else {
                    responder.fail(entity, json, "missing required argument: uuid".into());
                    continue;
                };
                args.insert("uuid".into(), uuid.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "bookmark_remove",
                    Value::Object(args),
                );
            }
            "agent.bookmark.unpin" => {
                let Some(uuid) = invocation.value("uuid") else {
                    responder.fail(entity, json, "missing required argument: uuid".into());
                    continue;
                };
                args.insert("uuid".into(), uuid.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "bookmark_unpin",
                    Value::Object(args),
                );
            }
            "agent.bookmark.folder_create" => {
                let Some(name) = invocation.value("name") else {
                    responder.fail(entity, json, "missing required argument: name".into());
                    continue;
                };
                args.insert("name".into(), name.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "bookmark_folder_create",
                    Value::Object(args),
                );
            }
            other => responder.fail(
                entity,
                json,
                format!("unknown bookmark subcommand: {other}"),
            ),
        }
    }
}

fn bookmark_pin(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.bookmark.pin" {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        let uuid = invocation.value("uuid");
        let url = invocation.value("url");
        let target = invocation.value("target");
        if uuid.is_some() && url.is_some() {
            responder.fail(
                entity,
                json,
                "bookmark pin accepts either --uuid or --url, not both".into(),
            );
            continue;
        }
        if let Some(uuid) = uuid {
            args.insert("uuid".into(), uuid.into());
        } else if let Some(url) = url {
            args.insert("url".into(), url.into());
            for key in ["title", "favicon_url"] {
                if let Some(value) = invocation.value(key) {
                    args.insert(key.into(), value.into());
                }
            }
        } else if let Some(target) = target {
            let is_url = target.split_once(':').is_some_and(|(scheme, rest)| {
                !rest.is_empty()
                    && scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
                    && scheme.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
                    })
            });
            if is_url {
                args.insert("url".into(), target.into());
                for key in ["title", "favicon_url"] {
                    if let Some(value) = invocation.value(key) {
                        args.insert(key.into(), value.into());
                    }
                }
            } else {
                args.insert("uuid".into(), target.into());
            }
        } else {
            responder.fail(entity, json, "bookmark pin requires a UUID or URL".into());
            continue;
        }
        responder.spawn_tool(
            entity,
            json,
            anchor,
            profile,
            "bookmark_pin",
            Value::Object(args),
        );
    }
}

fn settings_and_vault(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !invocation.command.starts_with("agent.settings.")
            && !invocation.command.starts_with("agent.vault.")
        {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.settings.get" => {
                let path = invocation
                    .value("path")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string);
                let request = responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "get_settings",
                    Value::Object(args),
                );
                responder
                    .commands
                    .entity(request)
                    .insert(SettingsFormat(path));
            }
            "agent.settings.set" => {
                let (Some(path), Some(raw)) = (invocation.value("path"), invocation.value("value"))
                else {
                    responder.fail(entity, json, "missing required arguments".into());
                    continue;
                };
                let value = if invocation.flag("string") {
                    Value::String(raw.to_string())
                } else {
                    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
                };
                args.insert("path".into(), path.into());
                args.insert("value".into(), value);
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "update_settings",
                    Value::Object(args),
                );
            }
            "agent.vault.status" => {
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "vault_status",
                    Value::Object(args),
                );
            }
            "agent.vault.open" => {
                if let Some(provider) = invocation.value("provider") {
                    args.insert("provider".into(), provider.into());
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "open_vault",
                    Value::Object(args),
                );
            }
            other => responder.fail(entity, json, format!("unknown subcommand: {other}")),
        }
    }
}

fn capture(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.screenshot"
            && !invocation.command.starts_with("agent.record.")
        {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.screenshot" => {
                if let Some(pane) = invocation.value("pane") {
                    args.insert("pane".into(), pane.into());
                }
                let request = responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile.clone(),
                    "screenshot",
                    Value::Object(args),
                );
                if let Some(out) = invocation.value("out") {
                    responder.commands.entity(request).insert(CliToolRequest {
                        invocation: entity,
                        json,
                        profile,
                        out_path: Some(PathBuf::from(out)),
                    });
                }
            }
            "agent.record.start" => {
                if let Some(pane) = invocation.value("pane") {
                    args.insert("pane".into(), pane.into());
                }
                if invocation.flag("gif") {
                    args.insert("gif".into(), json!(true));
                }
                if let Some(raw) = invocation.value("max_secs") {
                    match raw.parse::<u64>() {
                        Ok(secs) => {
                            args.insert("max_secs".into(), json!(secs));
                        }
                        Err(_) => {
                            responder.fail(
                                entity,
                                json,
                                format!("invalid --max-secs value: {raw}"),
                            );
                            continue;
                        }
                    }
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "record_start",
                    Value::Object(args),
                );
            }
            "agent.record.stop" => {
                if let Some(raw) = invocation
                    .value("dir")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    match CliIo::absolute_path(raw) {
                        Ok(dir) => {
                            args.insert("dir".into(), dir.into());
                        }
                        Err(error) => {
                            responder.fail(entity, json, error);
                            continue;
                        }
                    }
                }
                if let Some(name) = invocation.value("name") {
                    args.insert("name".into(), name.into());
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "record_stop",
                    Value::Object(args),
                );
            }
            other => responder.fail(entity, json, format!("unknown capture subcommand: {other}")),
        }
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
                if let Some(out) = invocation.value("out") {
                    responder.commands.entity(request).insert(CliToolRequest {
                        invocation: entity,
                        json,
                        profile,
                        out_path: Some(PathBuf::from(out)),
                    });
                }
            }
            "agent.simulator.tap" => {
                let (Some(x), Some(y)) = (invocation.value("x"), invocation.value("y")) else {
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
            let Some(raw) = invocation.value(key) else {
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
        if let Some(raw) = invocation.value("duration_ms") {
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
                let Some(text) = invocation.value("text") else {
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
                let Some(raw) = invocation.value("keycode") else {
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
                let Some(button) = invocation.value("button") else {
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
                let Some(command_id) = invocation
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
                let parsed = match invocation.value("args") {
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
                    if let Some(value) = invocation.value(key) {
                        args.insert(key.into(), value.into());
                    }
                }
                responder.spawn_tool(entity, json, anchor, profile, "notify", Value::Object(args));
            }
            "agent.profile.rename" => {
                let Some(name) = invocation.value("name") else {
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::path::Path;

    use vmux_ecs::JsonArguments;
    use vmux_ecs::cli::CliResult;
    use vmux_tool::ToolCommandFallback;

    use super::*;

    fn dispatch(command: &str, pairs: &[(&str, &[&str])]) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins(RoutePlugin);
        let mut arguments = BTreeMap::new();
        for (key, values) in pairs {
            arguments.insert(
                (*key).to_string(),
                values.iter().map(OsString::from).collect(),
            );
        }
        let invocation = app
            .world_mut()
            .spawn(CliInvocation {
                command: command.to_string(),
                arguments,
            })
            .id();
        app.update();
        (app, invocation)
    }

    fn routed_tool(app: &mut App) -> (String, Value, bool) {
        let mut query = app
            .world_mut()
            .query::<(&Name, &JsonArguments, Has<ToolCommandFallback>)>();
        let (name, args, fallback) = query.single(app.world()).unwrap();
        (name.as_str().to_string(), args.0.clone(), fallback)
    }

    #[test]
    fn open_page_folds_container_variants_and_rejects_conflicting_flags() {
        let (mut app, _) = dispatch(
            "agent.layout.open_page",
            &[
                ("url", &["https://example.com"]),
                ("target", &["auto"]),
                ("direction", &["right"]),
                ("focus", &["true"]),
            ],
        );
        let (tool, args, fallback) = routed_tool(&mut app);
        assert_eq!(tool, "open_page");
        assert!(!fallback);
        assert_eq!(args["url"], "https://example.com");
        assert_eq!(args["direction"], "right");
        assert_eq!(args["focus"], true);

        for (target, expected) in [
            ("place", "open_in_place"),
            ("stack", "open_in_new_stack"),
            ("tab", "open_in_new_tab"),
            ("space", "open_in_new_space"),
        ] {
            let (mut app, _) = dispatch(
                "agent.layout.open_page",
                &[("url", &["https://example.com"]), ("target", &[target])],
            );
            let (tool, _, fallback) = routed_tool(&mut app);
            assert_eq!(tool, expected);
            assert!(fallback);
        }

        let (app, invocation) = dispatch(
            "agent.layout.open_page",
            &[("target", &["tab"]), ("direction", &["left"])],
        );
        assert!(app.world().get::<CliResult>(invocation).unwrap().0.is_err());
    }

    #[test]
    fn ask_maps_question_and_multiple_options() {
        let (mut app, _) = dispatch(
            "agent.ask",
            &[
                ("question", &["Pick one"]),
                ("options", &["First", "Second", "Third"]),
            ],
        );
        let (tool, args, _) = routed_tool(&mut app);
        assert_eq!(tool, "request_user_choice");
        assert_eq!(args["question"], "Pick one");
        assert_eq!(args["options"], json!(["First", "Second", "Third"]));
    }

    #[test]
    fn settings_set_parses_json_or_falls_back_to_string() {
        let (mut app, _) = dispatch(
            "agent.settings.set",
            &[("path", &["auto_update"]), ("value", &["false"])],
        );
        assert_eq!(routed_tool(&mut app).1["value"], json!(false));

        let (mut app, _) = dispatch(
            "agent.settings.set",
            &[("path", &["appearance.mode"]), ("value", &["dark"])],
        );
        assert_eq!(routed_tool(&mut app).1["value"], json!("dark"));

        let (mut app, _) = dispatch(
            "agent.settings.set",
            &[
                ("path", &["custom.code"]),
                ("value", &["123"]),
                ("string", &["true"]),
            ],
        );
        assert_eq!(routed_tool(&mut app).1["value"], json!("123"));
    }

    #[test]
    fn bookmark_pin_accepts_uuid_or_url_positionally() {
        let (mut app, _) = dispatch(
            "agent.bookmark.pin",
            &[("target", &["https://vmux.ai"]), ("title", &["Vmux"])],
        );
        let (_, args, _) = routed_tool(&mut app);
        assert_eq!(args["url"], "https://vmux.ai");
        assert_eq!(args["title"], "Vmux");

        let (mut app, _) = dispatch("agent.bookmark.pin", &[("target", &["about:blank"])]);
        assert_eq!(routed_tool(&mut app).1["url"], "about:blank");

        let (mut app, _) = dispatch("agent.bookmark.pin", &[("target", &["bm-123"])]);
        assert_eq!(routed_tool(&mut app).1["uuid"], "bm-123");
    }

    #[test]
    fn project_select_and_record_stop_resolve_relative_paths_against_cli_cwd() {
        let (mut app, _) = dispatch("agent.project.select", &[("path", &["."])]);
        let resolved = routed_tool(&mut app).1["path"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(Path::new(&resolved).is_absolute());

        let (mut app, _) = dispatch("agent.project.select", &[]);
        assert!(routed_tool(&mut app).1.get("path").is_none());

        let (mut app, _) = dispatch("agent.record.stop", &[("dir", &["captures"])]);
        let dir = routed_tool(&mut app).1["dir"].as_str().unwrap().to_string();
        assert!(Path::new(&dir).is_absolute());
        assert!(dir.ends_with("captures"));

        let (mut app, _) = dispatch("agent.record.stop", &[]);
        assert!(routed_tool(&mut app).1.get("dir").is_none());
    }
}
