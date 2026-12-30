use std::path::PathBuf;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use serde_json::{Map, Value, json};
use vmux_ecs::HostShell;
use vmux_ecs::cli::{CliArgValue, CliArgValues, CliFlag, CliInvocation};
use vmux_manifest::cli::{
    CliArgTransform, CliArgType, CliArgumentManifest, CliCommandDecodeError, CliCommandManifest,
    RegisteredCliCommand,
};
use vmux_manifest::manifest::{FeatureManifest, ManifestPlugin};
use vmux_mcp::protocol::McpRequest;
use vmux_tool::{
    CliEnvAnchor, CliFail, CliPreparedCall, CliToolCall, CliToolSet, CliToolSpawn, CommandFallback,
};

use crate::platform::{AbsoluteCliPath, CliEnvConfig, ProcessCliEnv, ReadStdinText, ReadTextFile};

#[cfg(test)]
mod tests;

pub(super) struct RoutePlugin;

impl Plugin for RoutePlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<CliEnvConfig>() {
            app.insert_resource(CliEnvConfig::from(ProcessCliEnv));
        }
        app.configure_sets(
            Update,
            (
                CliToolSet::Decode,
                CliToolSet::DecodeFlush,
                CliToolSet::Route,
            )
                .chain(),
        )
        .add_plugins(ManifestPlugin::new(crate::plugin::Feature::MANIFEST))
        .add_observer(on_decode_error)
        .add_systems(
            Update,
            (sync_declarative, decode).in_set(CliToolSet::Decode),
        )
        .add_systems(Update, ApplyDeferred.in_set(CliToolSet::DecodeFlush))
        .add_systems(
            Update,
            (forward, ApplyDeferred, configure_request)
                .chain()
                .in_set(CliToolSet::Route),
        );
    }
}

#[derive(Component)]
struct DeclarativeToolRoute {
    command_id: String,
    tool: String,
    arguments: Vec<CliArgumentManifest>,
    default_timeout_secs: Option<u64>,
    command_fallback: bool,
}

struct FileOrStdinContent(String);

impl TryFrom<(&DeclarativeToolRoute, &CliInvocation, &str)> for FileOrStdinContent {
    type Error = String;

    fn try_from(
        (route, invocation, arg_id): (&DeclarativeToolRoute, &CliInvocation, &str),
    ) -> Result<Self, String> {
        let input_file = route
            .arguments
            .iter()
            .find(|item| item.transform == CliArgTransform::InputFile)
            .and_then(|item| CliArgValue::from((invocation, item.id.as_str())).0);
        let content = if let Some(file) = input_file {
            ReadTextFile::try_from(file)?.0
        } else if let Some(value) = CliArgValue::from((invocation, arg_id)).0
            && value != "-"
        {
            value.to_string()
        } else {
            ReadStdinText::try_from(())?.0
        };
        Ok(Self(content))
    }
}

struct ParsedScalar(Value);

impl TryFrom<(CliArgType, &str, &str)> for ParsedScalar {
    type Error = String;

    fn try_from((arg_type, raw, label): (CliArgType, &str, &str)) -> Result<Self, String> {
        let err = || format!("invalid {label} value: {raw}");
        let value = match arg_type {
            CliArgType::String => Value::String(raw.to_string()),
            CliArgType::Int => raw.parse::<i64>().ok().map(|v| json!(v)).ok_or_else(err)?,
            CliArgType::Uint => raw.parse::<u64>().ok().map(|v| json!(v)).ok_or_else(err)?,
            CliArgType::Bool => raw.parse::<bool>().ok().map(|v| json!(v)).ok_or_else(err)?,
            CliArgType::Flag => json!(true),
        };
        Ok(Self(value))
    }
}

struct TypedArgValue(Option<Value>);

impl TryFrom<(&CliInvocation, &CliArgumentManifest, &str)> for TypedArgValue {
    type Error = String;

    fn try_from(
        (invocation, argument, label): (&CliInvocation, &CliArgumentManifest, &str),
    ) -> Result<Self, String> {
        let effective = if argument.flag {
            CliArgType::Flag
        } else {
            argument.arg_type
        };
        if effective == CliArgType::Flag {
            return Ok(Self(
                CliFlag::from((invocation, argument.id.as_str()))
                    .0
                    .then(|| json!(true)),
            ));
        }
        if argument.multiple {
            let values = CliArgValues::from((invocation, argument.id.as_str())).0;
            if values.is_empty() {
                if argument.required {
                    return Err(format!("missing required argument: {}", argument.id));
                }
                return Ok(Self(None));
            }
            let parsed = values
                .into_iter()
                .map(|raw| ParsedScalar::try_from((effective, raw, label)).map(|scalar| scalar.0))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(Self(Some(Value::Array(parsed))));
        }
        if let Some(raw) = CliArgValue::from((invocation, argument.id.as_str())).0 {
            Ok(Self(Some(
                ParsedScalar::try_from((effective, raw, label))?.0,
            )))
        } else if argument.required {
            Err(format!("missing required argument: {}", argument.id))
        } else {
            Ok(Self(None))
        }
    }
}

struct JsonOrStringValue(Option<Value>);

impl TryFrom<(&DeclarativeToolRoute, &CliInvocation, &CliArgumentManifest)> for JsonOrStringValue {
    type Error = String;

    fn try_from(
        (route, invocation, argument): (
            &DeclarativeToolRoute,
            &CliInvocation,
            &CliArgumentManifest,
        ),
    ) -> Result<Self, String> {
        let Some(raw) = CliArgValue::from((invocation, argument.id.as_str())).0 else {
            return if argument.required {
                Err(format!("missing required argument: {}", argument.id))
            } else {
                Ok(Self(None))
            };
        };
        let raw_flag = route
            .arguments
            .iter()
            .find(|item| item.transform == CliArgTransform::RawStringFlag)
            .is_some_and(|flag| CliFlag::from((invocation, flag.id.as_str())).0);
        let value = if raw_flag {
            Value::String(raw.to_string())
        } else {
            serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
        };
        Ok(Self(Some(value)))
    }
}

fn sync_declarative(
    manifests: Query<&FeatureManifest, Added<FeatureManifest>>,
    mut commands: Commands,
) {
    for manifest in &manifests {
        let Some(cli) = &manifest.cli else {
            continue;
        };
        let mut stack: Vec<&CliCommandManifest> = cli.commands.iter().collect();
        while let Some(command) = stack.pop() {
            if let Some(tool) = &command.tool {
                commands.spawn((
                    Name::new(command.id.clone()),
                    DeclarativeToolRoute {
                        command_id: command.id.clone(),
                        tool: tool.clone(),
                        arguments: command.arguments.clone(),
                        default_timeout_secs: command.default_timeout_secs,
                        command_fallback: command.command_fallback,
                    },
                ));
            }
            stack.extend(command.commands.iter());
        }
    }
}

fn decode(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    registrations: Query<&RegisteredCliCommand>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        let Some(registration) = registrations
            .iter()
            .find(|entry| entry.command == invocation.command)
        else {
            continue;
        };
        commands.run_system_with(registration.decode, (entity, invocation.clone()));
    }
}

fn on_decode_error(
    trigger: On<Add<CliCommandDecodeError>>,
    invocations: Query<(&CliInvocation, &CliCommandDecodeError)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((invocation, error)) = invocations.get(entity) else {
        return;
    };
    let json = CliFlag::from((invocation, "json")).0;
    commands.queue(CliFail {
        invocation: entity,
        json,
        error: error.0.clone(),
    });
    commands.entity(entity).remove::<CliCommandDecodeError>();
}

fn forward(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    routes: Query<&DeclarativeToolRoute>,
    env_anchor: Option<Res<CliEnvAnchor>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        let Some(route) = routes
            .iter()
            .find(|entry| entry.command_id == invocation.command)
        else {
            continue;
        };
        let prepared = match CliPreparedCall::try_from((invocation, env_anchor.as_deref())) {
            Ok(prepared) => prepared,
            Err(error) => {
                commands.queue(CliFail::from((entity, error)));
                continue;
            }
        };
        let mut args = Map::new();
        let mut root_payload = None;
        let mut failed = None;
        for argument in &route.arguments {
            let id = argument.id.as_str();
            if argument.tool_arg.is_none() && matches!(id, "json" | "anchor" | "profile") {
                continue;
            }
            let key = argument.tool_arg.as_deref().unwrap_or(id);
            let label = argument
                .long
                .as_deref()
                .map_or_else(|| argument.id.clone(), |long| format!("--{long}"));
            let step = match argument.transform {
                CliArgTransform::InputFile
                | CliArgTransform::RawStringFlag
                | CliArgTransform::Omit
                | CliArgTransform::OutFilePath
                | CliArgTransform::TimeoutSecs => Ok(()),
                CliArgTransform::AbsPath => match CliArgValue::from((invocation, id)).0 {
                    Some(raw) if argument.required || !raw.trim().is_empty() => {
                        let target = if argument.required { raw } else { raw.trim() };
                        AbsoluteCliPath::try_from(target).map(|resolved| {
                            args.insert(key.to_string(), resolved.0.into());
                        })
                    }
                    None if argument.required => Err(format!("missing required argument: {id}")),
                    _ => Ok(()),
                },
                CliArgTransform::FileOrStdin => {
                    FileOrStdinContent::try_from((route, invocation, id)).map(|content| {
                        args.insert(key.to_string(), content.0.into());
                    })
                }
                CliArgTransform::JsonPayload => {
                    FileOrStdinContent::try_from((route, invocation, id))
                        .and_then(|text| {
                            serde_json::from_str::<Value>(&text.0)
                                .map_err(|error| format!("invalid JSON payload: {error}"))
                        })
                        .map(|value| root_payload = Some(value))
                }
                CliArgTransform::JsonOrString => {
                    JsonOrStringValue::try_from((route, invocation, argument)).map(|value| {
                        if let Some(value) = value.0 {
                            args.insert(key.to_string(), value);
                        }
                    })
                }
                CliArgTransform::None => {
                    TypedArgValue::try_from((invocation, argument, label.as_str())).map(|value| {
                        if let Some(value) = value.0 {
                            args.insert(key.to_string(), value);
                        }
                    })
                }
            };
            if let Err(error) = step {
                failed = Some(error);
                break;
            }
        }
        if let Some(error) = failed {
            commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error,
            });
        } else {
            commands.queue(CliToolSpawn {
                invocation: entity,
                command: invocation.command.clone(),
                prepared,
                tool: route.tool.clone(),
                arguments: root_payload.unwrap_or(Value::Object(args)),
                fallback: false,
            });
        }
    }
}

fn configure_request(
    mut requests: Query<(Entity, &mut CliToolCall), Added<CliToolCall>>,
    invocations: Query<&CliInvocation>,
    env_config: Res<CliEnvConfig>,
    routes: Query<&DeclarativeToolRoute>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut requests {
        let Some(route) = routes
            .iter()
            .find(|entry| entry.command_id == request.command)
        else {
            continue;
        };
        let Ok(invocation) = invocations.get(request.invocation) else {
            continue;
        };
        let mut timeout_secs = route.default_timeout_secs;
        let mut failed = None;
        for argument in &route.arguments {
            match argument.transform {
                CliArgTransform::OutFilePath => {
                    request.out_path = CliArgValue::from((invocation, argument.id.as_str()))
                        .0
                        .map(PathBuf::from);
                }
                CliArgTransform::TimeoutSecs => {
                    if let Some(raw) = CliArgValue::from((invocation, argument.id.as_str())).0 {
                        let label = argument
                            .long
                            .as_deref()
                            .map_or_else(|| argument.id.clone(), |long| format!("--{long}"));
                        match raw.parse::<u64>() {
                            Ok(secs) => timeout_secs = Some(secs),
                            Err(_) => {
                                failed = Some(format!("invalid {label} value: {raw}"));
                                break;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(error) = failed {
            commands.queue(CliFail {
                invocation: request.invocation,
                json: request.json,
                error,
            });
            commands.entity(request_entity).despawn();
            continue;
        }
        if let Some(secs) = timeout_secs {
            commands.entity(request_entity).insert((
                McpRequest {
                    run_block_timeout: Duration::from_secs(secs),
                    profile: request.profile.clone(),
                },
                HostShell(env_config.shell.clone().unwrap_or_default()),
            ));
        }
        if route.command_fallback {
            commands.entity(request_entity).insert(CommandFallback);
        }
    }
}
