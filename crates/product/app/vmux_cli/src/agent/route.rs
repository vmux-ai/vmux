use std::path::PathBuf;
use std::time::Duration;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde_json::{Map, Value, json};
use vmux_ecs::HostShell;
use vmux_ecs::cli::{CliInvocation, CliInvocationOps};
use vmux_feature::cli::{CliArgTransform, CliArgType, CliArgumentManifest, CliCommandManifest};
use vmux_feature::manifest::{FeatureManifest, FeaturePlugin};
use vmux_feature::{__private::inventory, CliCommandRegistration};
use vmux_mcp::protocol::McpRequest;
use vmux_tool::{CliResponder, CliToolRequest, CliToolSet, ToolCommandFallback};

use crate::driver::CliIo;

#[cfg(test)]
mod tests;

pub(super) struct RoutePlugin;

impl Plugin for RoutePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                CliToolSet::Decode,
                CliToolSet::DecodeFlush,
                CliToolSet::Route,
            )
                .chain(),
        )
        .add_plugins(FeaturePlugin::<crate::plugin::Feature>::default())
        .add_systems(Startup, register_commands)
        .add_systems(
            Update,
            (sync_declarative, decode).in_set(CliToolSet::Decode),
        )
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(CliToolSet::DecodeFlush),
        )
        .add_systems(
            Update,
            (
                forward,
                bevy_ecs::schedule::ApplyDeferred,
                configure_request,
            )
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

#[derive(SystemParam)]
struct DeclarativeRouter<'w, 's> {
    routes: Query<'w, 's, &'static DeclarativeToolRoute>,
    responder: CliResponder<'w, 's>,
}

impl DeclarativeRouter<'_, '_> {
    fn read_file_or_stdin(
        route: &DeclarativeToolRoute,
        ops: CliInvocationOps<'_>,
        arg_id: &str,
    ) -> Result<String, String> {
        let input_file = route
            .arguments
            .iter()
            .find(|item| item.transform == CliArgTransform::InputFile)
            .and_then(|item| ops.value(&item.id));
        if let Some(file) = input_file {
            CliIo::read_file(file)
        } else if let Some(value) = ops.value(arg_id)
            && value != "-"
        {
            Ok(value.to_string())
        } else {
            CliIo::read_stdin()
        }
    }

    fn parse_scalar(arg_type: CliArgType, raw: &str, label: &str) -> Result<Value, String> {
        let err = || format!("invalid {label} value: {raw}");
        match arg_type {
            CliArgType::String => Ok(Value::String(raw.to_string())),
            CliArgType::Int => raw.parse::<i64>().ok().map(|v| json!(v)).ok_or_else(err),
            CliArgType::Uint => raw.parse::<u64>().ok().map(|v| json!(v)).ok_or_else(err),
            CliArgType::Bool => raw.parse::<bool>().ok().map(|v| json!(v)).ok_or_else(err),
            CliArgType::Flag => Ok(json!(true)),
        }
    }

    fn insert_typed(
        ops: CliInvocationOps<'_>,
        argument: &CliArgumentManifest,
        key: &str,
        label: &str,
        args: &mut Map<String, Value>,
    ) -> Result<(), String> {
        let effective = if argument.flag {
            CliArgType::Flag
        } else {
            argument.arg_type
        };
        if effective == CliArgType::Flag {
            if ops.flag(&argument.id) {
                args.insert(key.to_string(), json!(true));
            }
            return Ok(());
        }
        if argument.multiple {
            let values = ops.values(&argument.id);
            if values.is_empty() {
                if argument.required {
                    return Err(format!("missing required argument: {}", argument.id));
                }
                return Ok(());
            }
            let parsed = values
                .into_iter()
                .map(|raw| Self::parse_scalar(effective, raw, label))
                .collect::<Result<Vec<_>, _>>()?;
            args.insert(key.to_string(), Value::Array(parsed));
            return Ok(());
        }
        if let Some(raw) = ops.value(&argument.id) {
            args.insert(key.to_string(), Self::parse_scalar(effective, raw, label)?);
        } else if argument.required {
            return Err(format!("missing required argument: {}", argument.id));
        }
        Ok(())
    }

    fn insert_json_or_string(
        route: &DeclarativeToolRoute,
        ops: CliInvocationOps<'_>,
        argument: &CliArgumentManifest,
        key: &str,
        args: &mut Map<String, Value>,
    ) -> Result<(), String> {
        let Some(raw) = ops.value(&argument.id) else {
            return if argument.required {
                Err(format!("missing required argument: {}", argument.id))
            } else {
                Ok(())
            };
        };
        let raw_flag = route
            .arguments
            .iter()
            .find(|item| item.transform == CliArgTransform::RawStringFlag)
            .is_some_and(|flag| ops.flag(&flag.id));
        let value = if raw_flag {
            Value::String(raw.to_string())
        } else {
            serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
        };
        args.insert(key.to_string(), value);
        Ok(())
    }
}

fn register_commands(mut commands: Commands) {
    for registration in inventory::iter::<CliCommandRegistration> {
        commands.spawn((Name::new(registration.command), *registration));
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
    registrations: Query<&CliCommandRegistration>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        let Some(registration) = registrations
            .iter()
            .find(|entry| entry.command == invocation.command)
        else {
            continue;
        };
        if let Err(error) = (registration.insert)(entity, invocation, &mut responder.commands) {
            let json = CliInvocationOps(invocation).flag("json");
            responder.fail(entity, json, error);
        }
    }
}

fn forward(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut router: DeclarativeRouter,
) {
    for (entity, invocation) in &invocations {
        let Some(route) = router
            .routes
            .iter()
            .find(|entry| entry.command_id == invocation.command)
        else {
            continue;
        };
        let Some((json, anchor, profile)) = router.responder.prepare(entity, invocation) else {
            continue;
        };
        let ops = CliInvocationOps(invocation);
        let mut args = Map::new();
        let mut root_payload = None;
        let mut failed = None;
        for argument in &route.arguments {
            if argument.tool_arg.is_none()
                && matches!(argument.id.as_str(), "json" | "anchor" | "profile")
            {
                continue;
            }
            let key = argument.tool_arg.as_deref().unwrap_or(&argument.id);
            let label = argument
                .long
                .as_deref()
                .map_or_else(|| argument.id.clone(), |long| format!("--{long}"));
            let step: Result<(), String> = match argument.transform {
                CliArgTransform::InputFile
                | CliArgTransform::RawStringFlag
                | CliArgTransform::Omit
                | CliArgTransform::OutFilePath
                | CliArgTransform::TimeoutSecs => Ok(()),
                CliArgTransform::AbsPath => match ops.value(&argument.id) {
                    Some(raw) if argument.required || !raw.trim().is_empty() => {
                        let target = if argument.required { raw } else { raw.trim() };
                        CliIo::absolute_path(target).map(|resolved| {
                            args.insert(key.to_string(), resolved.into());
                        })
                    }
                    None if argument.required => {
                        Err(format!("missing required argument: {}", argument.id))
                    }
                    _ => Ok(()),
                },
                CliArgTransform::FileOrStdin => {
                    DeclarativeRouter::read_file_or_stdin(route, ops, &argument.id).map(|content| {
                        args.insert(key.to_string(), content.into());
                    })
                }
                CliArgTransform::JsonPayload => {
                    DeclarativeRouter::read_file_or_stdin(route, ops, &argument.id)
                        .and_then(|text| {
                            serde_json::from_str::<Value>(&text)
                                .map_err(|error| format!("invalid JSON payload: {error}"))
                        })
                        .map(|value| root_payload = Some(value))
                }
                CliArgTransform::JsonOrString => {
                    DeclarativeRouter::insert_json_or_string(route, ops, argument, key, &mut args)
                }
                CliArgTransform::None => {
                    DeclarativeRouter::insert_typed(ops, argument, key, &label, &mut args)
                }
            };
            if let Err(error) = step {
                failed = Some(error);
                break;
            }
        }
        if let Some(error) = failed {
            router.responder.fail(entity, json, error);
            continue;
        }
        let payload = root_payload.unwrap_or(Value::Object(args));
        router.responder.spawn_tool(
            entity,
            &invocation.command,
            json,
            anchor,
            profile,
            &route.tool,
            payload,
        );
    }
}

fn configure_request(
    mut requests: Query<(Entity, &mut CliToolRequest), Added<CliToolRequest>>,
    invocations: Query<&CliInvocation>,
    mut router: DeclarativeRouter,
) {
    for (request_entity, mut request) in &mut requests {
        let Some(route) = router
            .routes
            .iter()
            .find(|entry| entry.command_id == request.command)
        else {
            continue;
        };
        let Ok(invocation) = invocations.get(request.invocation) else {
            continue;
        };
        let ops = CliInvocationOps(invocation);
        let mut timeout_secs = route.default_timeout_secs;
        let mut failed = None;
        for argument in &route.arguments {
            match argument.transform {
                CliArgTransform::OutFilePath => {
                    request.out_path = ops.value(&argument.id).map(PathBuf::from);
                }
                CliArgTransform::TimeoutSecs => {
                    if let Some(raw) = ops.value(&argument.id) {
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
            router
                .responder
                .fail(request.invocation, request.json, error);
            router.responder.commands.entity(request_entity).despawn();
            continue;
        }
        if let Some(secs) = timeout_secs {
            router.responder.commands.entity(request_entity).insert((
                McpRequest {
                    run_block_timeout: Duration::from_secs(secs),
                    profile: request.profile.clone(),
                },
                HostShell(CliIo::env_var("SHELL").unwrap_or_default()),
            ));
        }
        if route.command_fallback {
            router
                .responder
                .commands
                .entity(request_entity)
                .insert(ToolCommandFallback);
        }
    }
}
