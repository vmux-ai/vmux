use super::super::AgentCliSet;
use super::super::CliResponder;
use super::super::SpaceListFormat;
use crate::driver::CliIo;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use vmux_ecs::cli::CliInvocation;

pub(super) struct ContentRoutePlugin;

impl Plugin for ContentRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (project, ask, knowledge_read, knowledge_write, space).in_set(AgentCliSet::Route),
        );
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
                if let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation)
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
                    if let Some(value) = vmux_ecs::cli::CliInvocationOps(invocation).value(key) {
                        args.insert(key.into(), value.into());
                    }
                }
                if let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation)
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
                if vmux_ecs::cli::CliInvocationOps(invocation).flag("create") {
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
        let Some(question) = vmux_ecs::cli::CliInvocationOps(invocation).value("question") else {
            responder.fail(entity, json, "missing required argument: question".into());
            continue;
        };
        let options = vmux_ecs::cli::CliInvocationOps(invocation)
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
                let Some(query) = vmux_ecs::cli::CliInvocationOps(invocation).value("query") else {
                    responder.fail(entity, json, "missing required argument: query".into());
                    continue;
                };
                args.insert("query".into(), query.into());
                if let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation).value("limit") {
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
                let Some(path) = vmux_ecs::cli::CliInvocationOps(invocation).value("path") else {
                    responder.fail(entity, json, "missing required argument: path".into());
                    continue;
                };
                args.insert("path".into(), path.into());
                let mut valid = true;
                for key in ["line", "limit"] {
                    if let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation).value(key) {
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
        let Some(title) = vmux_ecs::cli::CliInvocationOps(invocation).value("title") else {
            responder.fail(entity, json, "missing required argument: title".into());
            continue;
        };
        let content = if let Some(file) = vmux_ecs::cli::CliInvocationOps(invocation).value("file")
        {
            CliIo::read_file(file)
        } else if let Some(value) = vmux_ecs::cli::CliInvocationOps(invocation).value("content")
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
                if let Some(path) = vmux_ecs::cli::CliInvocationOps(invocation).value("path") {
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
                if let Some(name) = vmux_ecs::cli::CliInvocationOps(invocation).value("name") {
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
                let (Some(space_id), Some(name)) = (
                    vmux_ecs::cli::CliInvocationOps(invocation).value("space_id"),
                    vmux_ecs::cli::CliInvocationOps(invocation).value("name"),
                ) else {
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
                let Some(space_id) = vmux_ecs::cli::CliInvocationOps(invocation).value("space_id")
                else {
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
