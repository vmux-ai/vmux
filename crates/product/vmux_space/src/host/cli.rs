use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde_json::{Map, Value, json};
use vmux_api::protocol::AgentSpace;
use vmux_api::target::TargetSpec;
use vmux_ecs::cli::{CliInvocation, CliToolSet};
use vmux_tool::{
    CliEnvAnchor, CliFail, CliPreparedCall, CliRenderedOutput, CliToolCall, CliToolCompleted,
    CliToolSpawn, CompletedCliTool,
};

use crate::cli_commands::{AgentSpaceDelete, AgentSpaceList, AgentSpaceRename};

pub(super) struct SpaceCliPlugin;

impl Plugin for SpaceCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (route_list, route_rename, route_delete).in_set(CliToolSet::Route),
        )
        .add_systems(Update, format_list.in_set(CliToolSet::Format));
    }
}

fn route_list(
    invocations: Populated<(Entity, &CliInvocation, &AgentSpaceList), Added<AgentSpaceList>>,
    env_anchor: Option<Res<CliEnvAnchor>>,
    mut commands: Commands,
) {
    for (entity, invocation, command) in &invocations {
        let prepared = match CliPreparedCall::try_from((invocation, env_anchor.as_deref())) {
            Ok(prepared) => prepared,
            Err(error) => {
                commands.queue(CliFail::from((entity, error)));
                continue;
            }
        };
        let mut args = Map::new();
        if let Some(raw_target) = command.target.as_deref() {
            if let Err(error) = TargetSpec::try_from(raw_target) {
                commands.queue(CliFail {
                    invocation: entity,
                    json: prepared.json,
                    error: error.to_string(),
                });
                continue;
            }
            args.insert("target".into(), raw_target.into());
        }
        commands.queue(CliToolSpawn {
            invocation: entity,
            command: invocation.command.clone(),
            prepared,
            tool: "list_spaces".into(),
            arguments: Value::Object(args),
            fallback: false,
        });
    }
}

fn route_rename(
    invocations: Populated<(Entity, &CliInvocation, &AgentSpaceRename), Added<AgentSpaceRename>>,
    env_anchor: Option<Res<CliEnvAnchor>>,
    mut commands: Commands,
) {
    for (entity, invocation, command) in &invocations {
        let prepared = match CliPreparedCall::try_from((invocation, env_anchor.as_deref())) {
            Ok(prepared) => prepared,
            Err(error) => {
                commands.queue(CliFail::from((entity, error)));
                continue;
            }
        };
        if let Some(raw_target) = command.target.as_deref() {
            if let Err(error) = TargetSpec::try_from(raw_target) {
                commands.queue(CliFail {
                    invocation: entity,
                    json: prepared.json,
                    error: error.to_string(),
                });
                continue;
            }
            let new_name = command
                .name
                .clone()
                .unwrap_or_else(|| command.space_id.clone());
            if new_name.trim().is_empty() {
                commands.queue(CliFail {
                    invocation: entity,
                    json: prepared.json,
                    error: "space rename requires a new name".into(),
                });
                continue;
            }
            commands.queue(CliToolSpawn {
                invocation: entity,
                command: invocation.command.clone(),
                prepared,
                tool: "rename_space".into(),
                arguments: json!({ "target": raw_target, "name": new_name }),
                fallback: false,
            });
            continue;
        }
        let Some(name) = command.name.clone() else {
            commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error: "space rename requires <SPACE_ID> <NAME> or --target <TARGET> <NAME>".into(),
            });
            continue;
        };
        commands.queue(CliToolSpawn {
            invocation: entity,
            command: invocation.command.clone(),
            prepared,
            tool: "rename_space".into(),
            arguments: json!({ "space_id": command.space_id, "name": name }),
            fallback: false,
        });
    }
}

fn route_delete(
    invocations: Populated<(Entity, &CliInvocation, &AgentSpaceDelete), Added<AgentSpaceDelete>>,
    env_anchor: Option<Res<CliEnvAnchor>>,
    mut commands: Commands,
) {
    for (entity, invocation, command) in &invocations {
        let prepared = match CliPreparedCall::try_from((invocation, env_anchor.as_deref())) {
            Ok(prepared) => prepared,
            Err(error) => {
                commands.queue(CliFail::from((entity, error)));
                continue;
            }
        };
        if command.space_id.is_some() && command.target.is_some() {
            commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error: "space delete accepts either SPACE_ID or --target, not both".into(),
            });
            continue;
        }
        if let Some(raw_target) = command.target.as_deref() {
            if let Err(error) = TargetSpec::try_from(raw_target) {
                commands.queue(CliFail {
                    invocation: entity,
                    json: prepared.json,
                    error: error.to_string(),
                });
                continue;
            }
            commands.queue(CliToolSpawn {
                invocation: entity,
                command: invocation.command.clone(),
                prepared,
                tool: "delete_space".into(),
                arguments: json!({ "target": raw_target }),
                fallback: false,
            });
            continue;
        }
        let Some(space_id) = command.space_id.clone() else {
            commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error: "space delete requires a SPACE_ID or --target".into(),
            });
            continue;
        };
        commands.queue(CliToolSpawn {
            invocation: entity,
            command: invocation.command.clone(),
            prepared,
            tool: "delete_space".into(),
            arguments: json!({ "space_id": space_id }),
            fallback: false,
        });
    }
}

fn format_list(
    requests: Query<(Entity, &CliToolCall, &CliToolCompleted), CompletedCliTool>,
    mut commands: Commands,
) {
    for (entity, request, completed) in &requests {
        if request.command != "agent.space.list"
            || request.json
            || completed.image.is_some()
            || completed.command_ok
        {
            continue;
        }
        let rendered = match serde_json::from_str::<Vec<AgentSpace>>(&completed.text) {
            Ok(spaces) => spaces
                .iter()
                .map(|space| {
                    let marker = if space.is_active { "*" } else { " " };
                    format!("{marker} {}\t{}\t({})", space.id, space.name, space.profile)
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Err(_) => completed.text.clone(),
        };
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_list_formatting_produces_concise_default_and_skips_json() {
        let mut app = App::new();
        app.add_systems(Update, format_list);
        let payload = r#"[{"id":"s1","name":"Work","profile":"personal","is_active":true}]"#;
        let plain = app
            .world_mut()
            .spawn((
                CliToolCall {
                    invocation: Entity::PLACEHOLDER,
                    command: "agent.space.list".into(),
                    json: false,
                    profile: None,
                    out_path: None,
                },
                CliToolCompleted {
                    text: payload.into(),
                    image: None,
                    command_ok: false,
                },
            ))
            .id();
        let json = app
            .world_mut()
            .spawn((
                CliToolCall {
                    invocation: Entity::PLACEHOLDER,
                    command: "agent.space.list".into(),
                    json: true,
                    profile: None,
                    out_path: None,
                },
                CliToolCompleted {
                    text: payload.into(),
                    image: None,
                    command_ok: false,
                },
            ))
            .id();
        app.update();

        assert_eq!(
            app.world().get::<CliRenderedOutput>(plain).unwrap().0,
            Ok("* s1\tWork\t(personal)".into())
        );
        assert!(app.world().get::<CliRenderedOutput>(json).is_none());
    }
}
