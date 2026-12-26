use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::any_with_component;
use serde::Deserialize;
use serde_json::Value;
use vmux_api::protocol::{
    AgentPayload, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage, JsonValue,
};
use vmux_ecs::ToolCallSet;
use vmux_ecs::cli::{CliInvocation, CliToolSet};
use vmux_ecs::service::ServiceRequest;
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{
    AddedTool, CliRenderedOutput, CliToolCall, CliToolCompleted, CompletedCliTool, ToolCommand,
    ToolInputPlugin, ToolQuery, ToolQueryMessage, ToolQueryPlugin,
};

use super::agent::{AgentGetSettings, AgentUpdateSettings};

pub struct SettingToolPlugin;

impl Plugin for SettingToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            super::flag_tool::FlagToolPlugin,
            ToolInputPlugin::<GetSettingsTool>::default(),
            ToolInputPlugin::<UpdateSettingsTool>::default(),
            ToolQueryPlugin::<AgentGetSettings>::default(),
        ))
        .add_systems(
            Update,
            (
                get_settings
                    .pipe(apply_queries)
                    .run_if(any_with_component::<GetSettingsTool>),
                update_settings
                    .pipe(apply_invocations)
                    .run_if(any_with_component::<UpdateSettingsTool>),
            )
                .in_set(ToolCallSet::Dispatch),
        )
        .add_systems(
            PostUpdate,
            answer_settings_queries
                .pipe(send_query_results)
                .run_if(on_message::<ToolQueryMessage<AgentGetSettings>>),
        )
        .add_systems(
            Update,
            format_get
                .pipe(apply_rendered_outputs)
                .in_set(CliToolSet::Format)
                .run_if(any_with_component::<CliToolCompleted>),
        );
    }
}

fn answer_settings_queries(
    mut queries: MessageReader<ToolQueryMessage<AgentGetSettings>>,
    documents: Query<&crate::SettingsDocument>,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut replies = Vec::new();
    let document = documents.iter().next();
    for request in queries.read() {
        let result = match document {
            Some(document) => {
                serde_json::to_string(&document.values).map_err(|error| error.to_string())
            }
            None => Err("settings unavailable".to_string()),
        };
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
            AgentQueryResult::text(request_id, result),
        )));
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct GetSettingsTool {}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateSettingsTool {
    path: String,
    value: Value,
}

fn get_settings(
    calls: Query<Entity, AddedTool<GetSettingsTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for request in &calls {
        outcomes.push((
            request,
            AgentRequest::try_from(AgentPayload(&AgentGetSettings)),
        ));
    }
    outcomes
}

fn update_settings(
    requests: Query<(Entity, &UpdateSettingsTool), AddedTool<UpdateSettingsTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let command = if args.path.trim().is_empty() {
            Err("update_settings.path is empty".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentUpdateSettings {
                path: args.path.clone(),
                value: JsonValue::from(args.value.clone()),
            }))
        };
        outcomes.push((entity, command));
    }
    outcomes
}

fn apply_queries(
    In(outcomes): In<Vec<(Entity, Result<AgentRequest, String>)>>,
    mut commands: Commands,
) {
    for (entity, query) in outcomes {
        commands.entity(entity).insert(ToolQuery(query));
    }
}

fn apply_invocations(
    In(outcomes): In<Vec<(Entity, Result<AgentRequest, String>)>>,
    mut commands: Commands,
) {
    for (entity, command) in outcomes {
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn format_get(
    requests: Query<(Entity, &CliToolCall, &CliToolCompleted), CompletedCliTool>,
    invocations: Query<&CliInvocation>,
) -> Vec<(Entity, Result<String, String>)> {
    let mut outcomes = Vec::new();
    for (entity, request, completed) in &requests {
        if request.command != "agent.settings.get"
            || completed.image.is_some()
            || completed.command_ok
        {
            continue;
        }
        let Some(path) = invocations
            .get(request.invocation)
            .ok()
            .and_then(|invocation| vmux_ecs::cli::CliArgValue::from((invocation, "path")).0)
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let result = serde_json::from_str::<Value>(&completed.text)
            .map_err(|error| format!("invalid settings snapshot: {error}"))
            .and_then(|root| {
                let mut current = &root;
                for segment in path.split('.') {
                    if segment.is_empty() {
                        continue;
                    }
                    if let Some((field, bracket)) = segment.split_once('[') {
                        if !field.is_empty() {
                            let Some(next) = current.get(field) else {
                                return Err(format!("setting path not found: {path}"));
                            };
                            current = next;
                        }
                        let mut rest = bracket;
                        loop {
                            let Some((index_str, tail)) = rest.split_once(']') else {
                                return Err(format!("setting path not found: {path}"));
                            };
                            let Ok(index) = index_str.parse::<usize>() else {
                                return Err(format!("setting path not found: {path}"));
                            };
                            let Some(next) = current.get(index) else {
                                return Err(format!("setting path not found: {path}"));
                            };
                            current = next;
                            if let Some(next_rest) = tail.strip_prefix('[') {
                                rest = next_rest;
                            } else if tail.is_empty() {
                                break;
                            } else {
                                return Err(format!("setting path not found: {path}"));
                            }
                        }
                    } else {
                        let Some(next) = current.get(segment) else {
                            return Err(format!("setting path not found: {path}"));
                        };
                        current = next;
                    }
                }
                if request.json {
                    return Ok(current.to_string());
                }
                match current {
                    Value::String(text) => Ok(text.clone()),
                    other => serde_json::to_string_pretty(other).map_err(|error| error.to_string()),
                }
            });
        outcomes.push((entity, result));
    }
    outcomes
}

fn apply_rendered_outputs(
    In(outcomes): In<Vec<(Entity, Result<String, String>)>>,
    mut commands: Commands,
) {
    for (entity, result) in outcomes {
        commands.entity(entity).insert(CliRenderedOutput(result));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn settings_dot_path_extracts_nested_array_items() {
        let mut app = App::new();
        app.add_plugins(SettingToolPlugin);
        let snapshot = r#"{"appearance":{"mode":"dark"},"terminal":{"themes":[{"font_size":14}]}}"#;

        let inv_plain = app
            .world_mut()
            .spawn(CliInvocation {
                command: "agent.settings.get".into(),
                arguments: BTreeMap::from([("path".into(), vec!["appearance.mode".into()])]),
            })
            .id();
        let req_plain = app
            .world_mut()
            .spawn((
                CliToolCall {
                    invocation: inv_plain,
                    command: "agent.settings.get".into(),
                    json: false,
                    profile: None,
                    out_path: None,
                },
                CliToolCompleted {
                    text: snapshot.into(),
                    image: None,
                    command_ok: false,
                },
            ))
            .id();

        let inv_json = app
            .world_mut()
            .spawn(CliInvocation {
                command: "agent.settings.get".into(),
                arguments: BTreeMap::from([(
                    "path".into(),
                    vec!["terminal.themes[0].font_size".into()],
                )]),
            })
            .id();
        let req_json = app
            .world_mut()
            .spawn((
                CliToolCall {
                    invocation: inv_json,
                    command: "agent.settings.get".into(),
                    json: true,
                    profile: None,
                    out_path: None,
                },
                CliToolCompleted {
                    text: snapshot.into(),
                    image: None,
                    command_ok: false,
                },
            ))
            .id();

        app.update();
        assert_eq!(
            app.world().get::<CliRenderedOutput>(req_plain).unwrap().0,
            Ok("dark".into())
        );
        assert_eq!(
            app.world().get::<CliRenderedOutput>(req_json).unwrap().0,
            Ok("14".into())
        );
    }
}
