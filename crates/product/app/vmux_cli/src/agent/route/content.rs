use super::super::AgentCliSet;
use super::super::CliResponder;
use super::super::SpaceListFormat;
use crate::driver::CliIo;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Map, Value, json};
use vmux_ecs::cli::CliInvocation;

pub(super) struct ContentRoutePlugin;

impl Plugin for ContentRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                project_select,
                project_worktree,
                ask,
                knowledge_write,
                space_list,
            )
                .in_set(AgentCliSet::Route),
        );
    }
}

#[vmux_feature::cli_command("agent.project.select")]
#[derive(Component)]
struct ProjectSelectCommand {
    path: Option<String>,
}

#[vmux_feature::cli_command("agent.project.worktree")]
#[derive(Component)]
struct ProjectWorktreeCommand {
    branch: Option<String>,
    path: Option<String>,
    task: Option<String>,
    create: bool,
}

#[vmux_feature::cli_command("agent.ask")]
#[derive(Component)]
struct AskCommand {
    question: String,
    options: Vec<String>,
}

#[vmux_feature::cli_command("agent.knowledge.write")]
#[derive(Component)]
struct KnowledgeWriteCommand {
    title: String,
    content: Option<String>,
    path: Option<String>,
    file: Option<String>,
}

#[vmux_feature::cli_command("agent.space.list")]
#[derive(Component)]
struct SpaceListCommand;

fn project_select(
    invocations: Query<
        (Entity, &CliInvocation, &ProjectSelectCommand),
        Added<ProjectSelectCommand>,
    >,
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

fn project_worktree(
    invocations: Query<
        (Entity, &CliInvocation, &ProjectWorktreeCommand),
        Added<ProjectWorktreeCommand>,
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

fn ask(
    invocations: Query<(Entity, &CliInvocation, &AskCommand), Added<AskCommand>>,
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

fn knowledge_write(
    invocations: Query<
        (Entity, &CliInvocation, &KnowledgeWriteCommand),
        Added<KnowledgeWriteCommand>,
    >,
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

fn space_list(
    invocations: Query<(Entity, &CliInvocation), Added<SpaceListCommand>>,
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
