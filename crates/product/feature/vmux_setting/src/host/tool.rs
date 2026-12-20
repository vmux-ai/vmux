use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::Value;
use vmux_api::BinEvent;
use vmux_api::protocol::{AgentQueryResult, AgentRequest, ClientMessage, JsonValue};
use vmux_ecs::cli::{CliInvocation, CliInvocationOps};
use vmux_ecs::service::{ServiceMessageSet, ServiceRequest};
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{
    AddedTool, CliRenderedOutput, CliToolCompleted, CliToolRequest, CliToolSet, CompletedCliTool,
    ToolCommand, ToolDispatchSet, ToolQuery, ToolQueryHandled, ToolQueryRequest, ToolQueryRouteSet,
};

use super::agent::{AgentGetSettings, AgentUpdateSettings};

pub struct SettingToolPlugin;

impl Plugin for SettingToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .add_message::<ToolQueryRequest>()
            .add_message::<ToolQueryHandled>()
            .add_message::<ServiceRequest>()
            .add_systems(
                Update,
                (get_settings, update_settings).in_set(ToolDispatchSet),
            )
            .add_systems(
                Update,
                answer_settings_queries
                    .in_set(ToolQueryRouteSet)
                    .after(ServiceMessageSet),
            )
            .add_systems(Update, format_get.in_set(CliToolSet::Format));
    }
}

fn answer_settings_queries(
    mut queries: MessageReader<ToolQueryRequest>,
    document: Option<Res<crate::SettingsDocument>>,
    mut handled: MessageWriter<ToolQueryHandled>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in queries.read() {
        if request.query.id != AgentGetSettings::ID {
            continue;
        }
        handled.write(ToolQueryHandled(request.request_id));
        let result = match serde_json::from_slice::<AgentGetSettings>(&request.query.body) {
            Ok(_) => match document.as_deref() {
                Some(document) => {
                    serde_json::to_string(&document.values).map_err(|error| error.to_string())
                }
                None => Err("settings unavailable".to_string()),
            },
            Err(error) => Err(error.to_string()),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(request.request_id, result),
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

fn get_settings(mut commands: Commands, calls: Query<Entity, AddedTool<GetSettingsTool>>) {
    for request in &calls {
        commands
            .entity(request)
            .insert(ToolQuery(AgentRequest::encode(&AgentGetSettings)));
    }
}

fn update_settings(
    mut commands: Commands,
    requests: Query<(Entity, &UpdateSettingsTool), AddedTool<UpdateSettingsTool>>,
) {
    for (entity, args) in &requests {
        let command = if args.path.trim().is_empty() {
            Err("update_settings.path is empty".to_string())
        } else {
            AgentRequest::encode(&AgentUpdateSettings {
                path: args.path.clone(),
                value: JsonValue::from(args.value.clone()),
            })
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn format_get(
    requests: Query<(Entity, &CliToolRequest, &CliToolCompleted), CompletedCliTool>,
    invocations: Query<&CliInvocation>,
    mut commands: Commands,
) {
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
            .and_then(|invocation| CliInvocationOps(invocation).value("path"))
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
                CliToolRequest {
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
                CliToolRequest {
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
