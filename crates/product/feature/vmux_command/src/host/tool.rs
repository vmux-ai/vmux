use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use vmux_api::BinEvent;
use vmux_api::protocol::{
    AgentListCommands, AgentNotify, AgentQueryResult, AgentRequest, ClientMessage, JsonValue,
};
use vmux_ecs::cli::CliInvocation;
use vmux_ecs::service::{ServiceMessageSet, ServiceRequest};
use vmux_ecs::{JsonArguments, ProcessAnchor};
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{
    AddedTool, CliRenderedOutput, CliResponder, CliToolCompleted, CliToolRequest, CliToolSet,
    CompletedCliTool, ToolCommand, ToolCommandFallback, ToolDispatchSet, ToolQuery,
    ToolQueryHandled, ToolQueryRequest, ToolQueryRouteSet, UnclaimedToolInvocation,
};

use crate::cli_commands::{AgentUi, AgentUiList};

#[vmux_api::agent]
pub struct AgentInvokeCommand {
    pub id: String,
    #[rkyv(attr(allow(dead_code)))]
    pub args: JsonValue,
}

pub struct CommandToolPlugin;

impl Plugin for CommandToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .add_message::<ToolQueryRequest>()
            .add_message::<ToolQueryHandled>()
            .add_message::<ServiceRequest>()
            .add_systems(Update, (open, notify, dispatch).in_set(ToolDispatchSet))
            .add_systems(
                Update,
                answer.in_set(ToolQueryRouteSet).after(ServiceMessageSet),
            )
            .add_systems(
                Update,
                (list_ui_commands, invoke_ui_command).in_set(CliToolSet::Route),
            )
            .add_systems(Update, format_ui_commands.in_set(CliToolSet::Format));
    }
}

fn dispatch(
    mut commands: Commands,
    calls: Query<(Entity, &Name, &JsonArguments), Added<UnclaimedToolInvocation>>,
) {
    for (entity, name, arguments) in &calls {
        commands
            .entity(entity)
            .insert(ToolCommand(AgentRequest::encode(&AgentInvokeCommand {
                id: name.as_str().to_string(),
                args: JsonValue::from(arguments.0.clone()),
            })));
    }
}

fn answer(
    mut queries: MessageReader<ToolQueryRequest>,
    commands: Query<&crate::CommandDefinition>,
    mut handled: MessageWriter<ToolQueryHandled>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in queries.read() {
        if request.query.id != AgentListCommands::ID {
            continue;
        }
        handled.write(ToolQueryHandled(request.request_id));
        if let Err(error) = serde_json::from_slice::<AgentListCommands>(&request.query.body) {
            service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::text(request.request_id, Err(error.to_string())),
            )));
            continue;
        }
        let mut tools = commands
            .iter()
            .filter_map(|definition| crate::CommandDefinitionOps(definition).agent_tool())
            .collect::<Vec<_>>();
        tools.sort_by(|left, right| left.name.cmp(&right.name));
        let result = serde_json::to_string(&tools).map_err(|error| error.to_string());
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(request.request_id, result),
        )));
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenCommandBarTool {
    mode: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct NotifyTool {
    title: Option<String>,
    body: Option<String>,
}

fn open(
    mut commands: Commands,
    requests: Query<(Entity, &OpenCommandBarTool), AddedTool<OpenCommandBarTool>>,
) {
    for (entity, args) in &requests {
        let result = match args.mode.as_deref().unwrap_or("default") {
            "default" => Ok("command_bar_open"),
            "commands" => Ok("command_bar_open_commands"),
            "path" => Ok("command_bar_open_path"),
            other => Err(format!("unknown command bar mode: {other}")),
        };
        let command = result.and_then(|id| {
            AgentRequest::encode(&AgentInvokeCommand {
                id: id.to_string(),
                args: JsonValue::Object(Vec::new()),
            })
        });
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn notify(mut commands: Commands, requests: Query<(Entity, &NotifyTool), AddedTool<NotifyTool>>) {
    for (entity, args) in &requests {
        commands
            .entity(entity)
            .insert(ToolCommand(AgentRequest::encode(&AgentNotify {
                title: args.title.clone(),
                body: args.body.clone(),
            })));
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
                command: invocation.command.clone(),
                json,
                profile,
                out_path: None,
            },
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
                let request = responder.spawn_tool(
                    entity,
                    &invocation.command,
                    json,
                    anchor,
                    profile,
                    command_id,
                    arguments,
                );
                responder
                    .commands
                    .entity(request)
                    .insert(ToolCommandFallback);
            }
            Err(error) => responder.fail(entity, json, error),
        }
    }
}

fn format_ui_commands(
    requests: Query<(Entity, &CliToolRequest, &CliToolCompleted), CompletedCliTool>,
    mut commands: Commands,
) {
    for (entity, request, completed) in &requests {
        if request.command != "agent.ui.list"
            || request.json
            || completed.image.is_some()
            || completed.command_ok
        {
            continue;
        }
        let rendered = match serde_json::from_str::<Value>(&completed.text) {
            Ok(Value::Array(items)) => {
                let mut lines = Vec::with_capacity(items.len());
                for item in &items {
                    let Some(name) = item.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    let description = item
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    lines.push(format!("{name}\t{description}"));
                }
                lines.join("\n")
            }
            _ => completed.text.clone(),
        };
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::JsonArguments;
    use vmux_tool::{
        ToolCatalog, ToolCatalogRequest, ToolDispatchError, ToolInvocation, ToolRegistryPlugin,
    };

    struct CommandToolFixture;

    impl CommandToolFixture {
        fn app() -> App {
            let mut app = App::new();
            app.add_plugins((ToolRegistryPlugin, CommandToolPlugin));
            app.update();
            app
        }

        fn definitions() -> Vec<String> {
            let mut app = Self::app();
            let request = app.world_mut().spawn(ToolCatalogRequest).id();
            app.update();
            app.world_mut()
                .entity_mut(request)
                .take::<ToolCatalog>()
                .unwrap()
                .0
                .into_iter()
                .map(|definition| definition.name)
                .collect()
        }

        fn dispatch(name: &str, arguments: Value) -> Result<AgentRequest, String> {
            let mut app = Self::app();
            let request = app
                .world_mut()
                .spawn((
                    Name::new(name.to_string()),
                    JsonArguments(arguments),
                    ToolInvocation,
                ))
                .id();
            app.update();
            if let Some(command) = app.world_mut().entity_mut(request).take::<ToolCommand>() {
                return command.0;
            }
            let error = app
                .world_mut()
                .entity_mut(request)
                .take::<ToolDispatchError>()
                .unwrap();
            Err(error.0)
        }
    }

    #[test]
    fn manifest_registers_command_tools() {
        assert_eq!(
            CommandToolFixture::definitions(),
            ["open_command_bar", "notify"]
        );
    }

    #[test]
    fn open_command_bar_dispatches_each_mode() {
        for (mode, id) in [
            ("default", "command_bar_open"),
            ("commands", "command_bar_open_commands"),
            ("path", "command_bar_open_path"),
        ] {
            assert_eq!(
                CommandToolFixture::dispatch("open_command_bar", json!({"mode": mode}),),
                AgentRequest::encode(&AgentInvokeCommand {
                    id: id.to_string(),
                    args: JsonValue::Object(Vec::new()),
                })
            );
        }
        assert!(
            CommandToolFixture::dispatch("open_command_bar", json!({"mode": "other"}),).is_err()
        );
    }

    #[test]
    fn notify_dispatches_optional_content() {
        assert_eq!(
            CommandToolFixture::dispatch("notify", json!({"title": "done", "body": "built X"}),),
            AgentRequest::encode(&AgentNotify {
                title: Some("done".to_string()),
                body: Some("built X".to_string()),
            })
        );
        assert_eq!(
            CommandToolFixture::dispatch("notify", json!({})),
            AgentRequest::encode(&AgentNotify {
                title: None,
                body: None,
            })
        );
    }

    #[test]
    fn ui_list_formatting_produces_concise_default_and_skips_json() {
        let mut app = App::new();
        app.add_plugins(CommandToolPlugin);
        let payload = r#"[{"name":"browser_reload","description":"Reload","input_schema":{}}]"#;
        let plain = app
            .world_mut()
            .spawn((
                CliToolRequest {
                    invocation: Entity::PLACEHOLDER,
                    command: "agent.ui.list".into(),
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
        let json_req = app
            .world_mut()
            .spawn((
                CliToolRequest {
                    invocation: Entity::PLACEHOLDER,
                    command: "agent.ui.list".into(),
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
            Ok("browser_reload\tReload".into())
        );
        assert!(app.world().get::<CliRenderedOutput>(json_req).is_none());
    }
}
