use super::super::AgentCliSet;
use super::super::CliResponder;
use super::super::SpaceListFormat;
use crate::driver::CliIo;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Map, Value, json};
use vmux_app::knowledge::cli_commands::AgentKnowledgeWrite;
use vmux_app::space::cli_commands::{AgentProjectSelect, AgentProjectWorktree, AgentSpaceList};
use vmux_ecs::cli::CliInvocation;

pub(super) struct ProjectKnowledgePlugin;

impl Plugin for ProjectKnowledgePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (select_project, create_worktree, list_spaces, write_note).in_set(AgentCliSet::Route),
        );
    }
}

fn select_project(
    invocations: Query<(Entity, &CliInvocation, &AgentProjectSelect), Added<AgentProjectSelect>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        if let Some(raw) = command
            .path
            .as_deref()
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
}

fn create_worktree(
    invocations: Query<
        (Entity, &CliInvocation, &AgentProjectWorktree),
        Added<AgentProjectWorktree>,
    >,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        if let Some(branch) = &command.branch {
            args.insert("branch".into(), branch.clone().into());
        }
        if let Some(task) = &command.task {
            args.insert("task".into(), task.clone().into());
        }
        if let Some(raw) = command
            .path
            .as_deref()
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
        if command.create {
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
}

fn list_spaces(
    invocations: Query<(Entity, &CliInvocation), Added<AgentSpaceList>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let request = responder.spawn_tool(
            entity,
            json,
            anchor,
            profile,
            "list_spaces",
            Value::Object(Map::new()),
        );
        responder.commands.entity(request).insert(SpaceListFormat);
    }
}

fn write_note(
    invocations: Query<(Entity, &CliInvocation, &AgentKnowledgeWrite), Added<AgentKnowledgeWrite>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let content = if let Some(file) = &command.file {
            CliIo::read_file(file)
        } else if let Some(value) = &command.content
            && value != "-"
        {
            Ok(value.clone())
        } else {
            CliIo::read_stdin()
        };
        match content {
            Ok(content) => {
                let mut args = Map::new();
                args.insert("title".into(), command.title.clone().into());
                args.insert("content".into(), content.into());
                if let Some(path) = &command.path {
                    args.insert("path".into(), path.clone().into());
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
