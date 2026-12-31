use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use vmux_api::protocol::{
    AgentCommandTool, AgentListCommands, AgentNotify, AgentPayload, AgentQueryResult, AgentRequest,
    AgentRequestId, ClientMessage, JsonValue,
};
use vmux_ecs::cli::{CliInvocation, CliToolSet};
use vmux_ecs::{JsonArguments, ProcessAnchor, ToolCallSet};
use vmux_manifest::command::CommandDefinition;
use vmux_manifest::manifest::ManifestPlugin;
use vmux_tool::{
    AddedTool, CliEnvAnchor, CliFail, CliPreparedCall, CliRenderedOutput, CliToolCall,
    CliToolCompleted, CliToolSpawn, CommandCall, CompletedCliTool, QueryCall, QueryMessage,
    ToolInputPlugin, ToolQueryPlugin, UnclaimedToolInvocation,
};
use vmux_transport::ServiceRequest;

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
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            ToolInputPlugin::<OpenCommandBarTool>::default(),
            ToolInputPlugin::<NotifyTool>::default(),
            ToolQueryPlugin::<AgentListCommands>::default(),
        ))
        .add_systems(
            Update,
            (
                open.pipe(apply_invocations),
                notify.pipe(apply_invocations),
                dispatch.pipe(apply_invocations),
            )
                .in_set(ToolCallSet::Dispatch),
        )
        .add_systems(PostUpdate, answer.pipe(send_query_results))
        .add_systems(Update, (list_ui, invoke_ui).in_set(CliToolSet::Route))
        .add_systems(
            Update,
            format_ui
                .pipe(apply_rendered_outputs)
                .in_set(CliToolSet::Format),
        );
    }
}

fn dispatch(
    calls: Populated<(Entity, &Name, &JsonArguments), Added<UnclaimedToolInvocation>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, name, arguments) in &calls {
        outcomes.push((
            entity,
            AgentRequest::try_from(AgentPayload(&AgentInvokeCommand {
                id: name.as_str().to_string(),
                args: JsonValue::from(arguments.0.clone()),
            })),
        ));
    }
    outcomes
}

fn answer(
    mut queries: PopulatedMessageReader<QueryMessage<AgentListCommands>>,
    commands: Query<&CommandDefinition>,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut replies = Vec::new();
    for request in queries.read() {
        let mut tools = commands
            .iter()
            .filter_map(|definition| AgentCommandTool::try_from(definition).ok())
            .collect::<Vec<_>>();
        tools.sort_by(|left, right| left.name.cmp(&right.name));
        let result = serde_json::to_string(&tools).map_err(|error| error.to_string());
        replies.push((request.request_id, result));
    }
    replies
}

fn send_query_results(
    In(replies): In<Vec<(AgentRequestId, Result<String, String>)>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for (request_id, result) in replies {
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((request_id, result)),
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
    requests: Populated<(Entity, &OpenCommandBarTool), AddedTool<OpenCommandBarTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let result = match args.mode.as_deref().unwrap_or("default") {
            "default" => Ok("command_bar_open"),
            "commands" => Ok("command_bar_open_commands"),
            "path" => Ok("command_bar_open_path"),
            other => Err(format!("unknown command bar mode: {other}")),
        };
        let command = result.and_then(|id| {
            AgentRequest::try_from(AgentPayload(&AgentInvokeCommand {
                id: id.to_string(),
                args: JsonValue::Object(Vec::new()),
            }))
        });
        outcomes.push((entity, command));
    }
    outcomes
}

fn notify(
    requests: Populated<(Entity, &NotifyTool), AddedTool<NotifyTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        outcomes.push((
            entity,
            AgentRequest::try_from(AgentPayload(&AgentNotify {
                title: args.title.clone(),
                body: args.body.clone(),
            })),
        ));
    }
    outcomes
}

fn apply_invocations(
    In(outcomes): In<Vec<(Entity, Result<AgentRequest, String>)>>,
    mut commands: Commands,
) {
    for (entity, command) in outcomes {
        commands.entity(entity).insert(CommandCall(command));
    }
}

fn list_ui(
    invocations: Populated<(Entity, &CliInvocation), Added<AgentUiList>>,
    env_anchor: Option<Res<CliEnvAnchor>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        let prepared = match CliPreparedCall::try_from((invocation, env_anchor.as_deref())) {
            Ok(prepared) => prepared,
            Err(error) => {
                commands.queue(CliFail::from((entity, error)));
                continue;
            }
        };
        let mut request = commands.spawn((
            CliToolCall {
                invocation: entity,
                command: invocation.command.clone(),
                json: prepared.json,
                profile: prepared.profile,
                out_path: None,
            },
            QueryCall(AgentRequest::try_from(AgentPayload(&AgentListCommands))),
        ));
        if let Some(anchor) = prepared.anchor {
            request.insert(ProcessAnchor(anchor));
        }
    }
}

fn invoke_ui(
    invocations: Populated<(Entity, &CliInvocation, &AgentUi), Added<AgentUi>>,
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
        let Some(command_id) = command
            .command_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error: "missing UI command ID; run `vmux ui list` to inspect available commands"
                    .into(),
            });
            continue;
        };
        let parsed = match &command.args {
            Some(raw) => serde_json::from_str::<Value>(raw)
                .map_err(|error| format!("invalid --args JSON: {error}")),
            None => Ok(json!({})),
        };
        match parsed {
            Ok(arguments) => {
                commands.queue(CliToolSpawn {
                    invocation: entity,
                    command: invocation.command.clone(),
                    prepared,
                    tool: command_id.to_string(),
                    arguments,
                    fallback: true,
                });
            }
            Err(error) => commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error,
            }),
        }
    }
}

fn format_ui(
    requests: Populated<(Entity, &CliToolCall, &CliToolCompleted), CompletedCliTool>,
) -> Vec<(Entity, Result<String, String>)> {
    let mut outcomes = Vec::new();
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
        outcomes.push((entity, Ok(rendered)));
    }
    outcomes
}

fn apply_rendered_outputs(
    In(outcomes): In<Vec<(Entity, Result<String, String>)>>,
    mut commands: Commands,
) {
    for (entity, rendered) in outcomes {
        commands.entity(entity).insert(CliRenderedOutput(rendered));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::JsonArguments;
    use vmux_tool::{Catalog, CatalogQuery, Invocation, ToolDispatchError, ToolRegistryPlugin};

    struct CommandToolFixture;

    impl CommandToolFixture {
        fn app() -> App {
            let mut app = App::new();
            app.add_plugins((
                vmux_manifest::RegistryPlugin,
                ToolRegistryPlugin,
                CommandToolPlugin,
            ));
            app.update();
            app
        }

        fn definitions() -> Vec<String> {
            let mut app = Self::app();
            let request = app.world_mut().spawn(CatalogQuery).id();
            app.update();
            app.world_mut()
                .entity_mut(request)
                .take::<Catalog>()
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
                    Invocation,
                ))
                .id();
            app.update();
            if let Some(command) = app.world_mut().entity_mut(request).take::<CommandCall>() {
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
        let definitions = CommandToolFixture::definitions();
        assert!(definitions.iter().any(|name| name == "open_command_bar"));
        assert!(definitions.iter().any(|name| name == "notify"));
    }

    #[test]
    fn open_command_bar_dispatches_each_mode() {
        for (mode, id) in [
            ("default", "command_bar_open"),
            ("commands", "command_bar_open_commands"),
            ("path", "command_bar_open_path"),
        ] {
            assert_eq!(
                CommandToolFixture::dispatch("open_command_bar", json!({"mode": mode})),
                AgentRequest::try_from(AgentPayload(&AgentInvokeCommand {
                    id: id.to_string(),
                    args: JsonValue::Object(Vec::new()),
                }))
            );
        }
        assert!(
            CommandToolFixture::dispatch("open_command_bar", json!({"mode": "other"})).is_err()
        );
    }

    #[test]
    fn notify_dispatches_optional_content() {
        assert_eq!(
            CommandToolFixture::dispatch("notify", json!({"title": "done", "body": "built X"})),
            AgentRequest::try_from(AgentPayload(&AgentNotify {
                title: Some("done".to_string()),
                body: Some("built X".to_string()),
            }))
        );
        assert_eq!(
            CommandToolFixture::dispatch("notify", json!({})),
            AgentRequest::try_from(AgentPayload(&AgentNotify {
                title: None,
                body: None,
            }))
        );
    }

    #[test]
    fn ui_list_formatting_produces_concise_default_and_skips_json() {
        let mut app = App::new();
        app.add_plugins((vmux_manifest::RegistryPlugin, CommandToolPlugin));
        let payload = r#"[{"name":"browser_reload","description":"Reload","input_schema":{}}]"#;
        let plain = app
            .world_mut()
            .spawn((
                CliToolCall {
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
                CliToolCall {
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
