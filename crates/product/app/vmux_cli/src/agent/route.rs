use super::{AgentCliSet, CliResponder};
use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use bookmark_settings::BookmarkSettingsPlugin;
use capture::CaptureCliPlugin;
use interaction::InteractionCliPlugin;
use project_knowledge::ProjectKnowledgePlugin;
use serde_json::{Map, Value, json};
use terminal_layout::TerminalLayoutPlugin;
use vmux_ecs::cli::{CliInvocation, CliInvocationOps};
use vmux_feature::cli::{CliArgType, CliArgumentManifest, CliCommandManifest};
use vmux_feature::manifest::{FeatureManifest, FeaturePlugin};
use vmux_feature::{__private::inventory, CliCommandRegistration};

mod bookmark_settings;
mod capture;
mod interaction;
mod project_knowledge;
mod terminal_layout;
#[cfg(test)]
mod tests;

pub(super) struct RoutePlugin;

impl Plugin for RoutePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                AgentCliSet::Decode,
                AgentCliSet::DecodeFlush,
                AgentCliSet::Route,
            )
                .chain(),
        )
        .add_plugins((
            FeaturePlugin::<crate::plugin::Feature>::default(),
            TerminalLayoutPlugin,
            ProjectKnowledgePlugin,
            BookmarkSettingsPlugin,
            CaptureCliPlugin,
            InteractionCliPlugin,
        ))
        .add_systems(Startup, register_commands)
        .add_systems(
            Update,
            (sync_declarative, decode).in_set(AgentCliSet::Decode),
        )
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(AgentCliSet::DecodeFlush),
        )
        .add_systems(Update, forward.in_set(AgentCliSet::Route));
    }
}

#[derive(Component)]
struct DeclarativeToolRoute {
    command_id: String,
    tool: String,
    arguments: Vec<CliArgumentManifest>,
}

struct DeclarativeToolRouteOps<'a>(&'a DeclarativeToolRoute);

impl DeclarativeToolRouteOps<'_> {
    fn build_arguments(self, invocation: &CliInvocation) -> Result<Map<String, Value>, String> {
        let ops = CliInvocationOps(invocation);
        let mut args = Map::new();
        for argument in &self.0.arguments {
            if argument.tool_arg.is_none()
                && matches!(argument.id.as_str(), "json" | "anchor" | "profile")
            {
                continue;
            }
            let key = argument
                .tool_arg
                .as_deref()
                .unwrap_or(argument.id.as_str())
                .to_string();
            let effective_type = if argument.flag {
                CliArgType::Flag
            } else {
                argument.arg_type
            };
            let label = match &argument.long {
                Some(long) => format!("--{long}"),
                None => argument.id.clone(),
            };
            match effective_type {
                CliArgType::Flag => {
                    if ops.flag(&argument.id) {
                        args.insert(key, json!(true));
                    }
                }
                CliArgType::String => {
                    if let Some(value) = ops.value(&argument.id) {
                        args.insert(key, Value::String(value.to_string()));
                    } else if argument.required {
                        return Err(format!("missing required argument: {}", argument.id));
                    }
                }
                CliArgType::Int => {
                    if let Some(raw) = ops.value(&argument.id) {
                        let parsed = raw
                            .parse::<i64>()
                            .map_err(|_| format!("invalid {label} value: {raw}"))?;
                        args.insert(key, json!(parsed));
                    } else if argument.required {
                        return Err(format!("missing required argument: {}", argument.id));
                    }
                }
                CliArgType::Uint => {
                    if let Some(raw) = ops.value(&argument.id) {
                        let parsed = raw
                            .parse::<u64>()
                            .map_err(|_| format!("invalid {label} value: {raw}"))?;
                        args.insert(key, json!(parsed));
                    } else if argument.required {
                        return Err(format!("missing required argument: {}", argument.id));
                    }
                }
                CliArgType::Bool => {
                    if let Some(raw) = ops.value(&argument.id) {
                        let parsed = raw
                            .parse::<bool>()
                            .map_err(|_| format!("invalid {label} value: {raw}"))?;
                        args.insert(key, json!(parsed));
                    } else if argument.required {
                        return Err(format!("missing required argument: {}", argument.id));
                    }
                }
            }
        }
        Ok(args)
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
    routes: Query<&DeclarativeToolRoute>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        let Some(route) = routes
            .iter()
            .find(|entry| entry.command_id == invocation.command)
        else {
            continue;
        };
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        match DeclarativeToolRouteOps(route).build_arguments(invocation) {
            Ok(args) => {
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    &route.tool,
                    Value::Object(args),
                );
            }
            Err(error) => {
                responder.fail(entity, json, error);
            }
        }
    }
}
