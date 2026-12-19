use super::super::AgentCliSet;
use super::super::CliResponder;
use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde_json::{Map, Value, json};
use vmux_ecs::cli::{CliInvocation, CliInvocationOps};
use vmux_feature::cli::{CliArgType, CliCommandManifest};
use vmux_feature::manifest::FeatureManifest;
use vmux_feature::{__private::inventory, CliCommandRegistration};

pub(super) struct DeclarativeRoutePlugin;

impl Plugin for DeclarativeRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, register_commands)
            .add_systems(Update, decode.in_set(AgentCliSet::Decode))
            .add_systems(Update, forward.in_set(AgentCliSet::Route));
    }
}

#[derive(SystemParam)]
struct ManifestRouter<'w, 's> {
    manifests: Query<'w, 's, &'static FeatureManifest>,
}

impl ManifestRouter<'_, '_> {
    fn find(&self, command_id: &str) -> Option<&CliCommandManifest> {
        for manifest in &self.manifests {
            let Some(cli) = &manifest.cli else {
                continue;
            };
            if let Some(found) = Self::find_in(&cli.commands, command_id) {
                return Some(found);
            }
        }
        None
    }

    fn find_in<'a>(
        commands: &'a [CliCommandManifest],
        command_id: &str,
    ) -> Option<&'a CliCommandManifest> {
        for command in commands {
            if command.id == command_id {
                return Some(command);
            }
            if let Some(found) = Self::find_in(&command.commands, command_id) {
                return Some(found);
            }
        }
        None
    }

    fn build_arguments(
        command: &CliCommandManifest,
        invocation: &CliInvocation,
    ) -> Result<Map<String, Value>, String> {
        let ops = CliInvocationOps(invocation);
        let mut args = Map::new();
        for argument in &command.arguments {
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
    router: ManifestRouter,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        let Some(manifest) = router.find(&invocation.command) else {
            continue;
        };
        let Some(tool) = manifest.tool.as_deref() else {
            continue;
        };
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        match ManifestRouter::build_arguments(manifest, invocation) {
            Ok(args) => {
                responder.spawn_tool(entity, json, anchor, profile, tool, Value::Object(args));
            }
            Err(error) => {
                responder.fail(entity, json, error);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::OsString;

    use vmux_ecs::JsonArguments;
    use vmux_ecs::cli::CliResult;

    use super::*;

    const MANIFEST_SOURCE: &str = r#"(
        cli: Some((
            commands: [(
                id: "test.domain",
                name: "domain",
                commands: [
                    (
                        id: "test.domain.run",
                        name: "run",
                        tool: Some("domain_run"),
                        arguments: [
                            (id: "target_id", index: Some(1), required: true, tool_arg: Some("id")),
                            (id: "delta", long: Some("delta"), arg_type: Int),
                            (id: "limit", long: Some("limit"), arg_type: Uint),
                            (id: "strict", long: Some("strict"), arg_type: Bool),
                            (id: "clear", long: Some("clear"), flag: true, arg_type: Flag),
                            (id: "json", long: Some("json"), flag: true),
                        ],
                    ),
                ],
            )],
        )),
    )"#;

    #[vmux_feature::cli_command("test.typed.sample")]
    #[derive(Component, Debug, PartialEq, Eq)]
    struct TypedSampleCommand {
        label: String,
        count: Option<u32>,
        force: bool,
    }

    fn run_declarative(command: &str, pairs: &[(&str, &[&str])]) -> (App, Entity) {
        let mut app = App::new();
        app.configure_sets(
            Update,
            (
                AgentCliSet::Decode,
                AgentCliSet::DecodeFlush,
                AgentCliSet::Route,
            )
                .chain(),
        )
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(AgentCliSet::DecodeFlush),
        )
        .add_plugins(DeclarativeRoutePlugin);
        app.world_mut()
            .spawn(FeatureManifest::parse(MANIFEST_SOURCE));
        let mut arguments = BTreeMap::new();
        for (key, values) in pairs {
            arguments.insert(
                (*key).to_string(),
                values.iter().map(OsString::from).collect(),
            );
        }
        let invocation = app
            .world_mut()
            .spawn(CliInvocation {
                command: command.to_string(),
                arguments,
            })
            .id();
        app.update();
        (app, invocation)
    }

    #[test]
    fn forwards_typed_arguments_aliases_and_flags_and_omits_absent_flags() {
        let (mut app, _) = run_declarative(
            "test.domain.run",
            &[
                ("target_id", &["abc"]),
                ("delta", &["-300"]),
                ("limit", &["42"]),
                ("strict", &["false"]),
                ("clear", &["true"]),
                ("json", &["true"]),
            ],
        );
        let mut query = app.world_mut().query::<(&Name, &JsonArguments)>();
        let (name, args) = query.single(app.world()).unwrap();
        assert_eq!(name.as_str(), "domain_run");
        assert_eq!(
            args.0,
            json!({
                "id": "abc",
                "delta": -300,
                "limit": 42,
                "strict": false,
                "clear": true,
            })
        );

        let (mut app, _) = run_declarative("test.domain.run", &[("target_id", &["only"])]);
        let mut query = app.world_mut().query::<(&Name, &JsonArguments)>();
        let (_, args) = query.single(app.world()).unwrap();
        assert_eq!(args.0, json!({ "id": "only" }));
    }

    #[test]
    fn rejects_invalid_int_uint_bool_and_missing_required_arguments() {
        for (pairs, expected) in [
            (&[][..], "missing required argument: target_id"),
            (
                &[("target_id", &["ok"][..]), ("delta", &["nope"][..])][..],
                "invalid --delta value: nope",
            ),
            (
                &[("target_id", &["ok"][..]), ("limit", &["-5"][..])][..],
                "invalid --limit value: -5",
            ),
            (
                &[("target_id", &["ok"][..]), ("strict", &["maybe"][..])][..],
                "invalid --strict value: maybe",
            ),
        ] {
            let (app, invocation) = run_declarative("test.domain.run", pairs);
            let error = app
                .world()
                .get::<CliResult>(invocation)
                .unwrap()
                .0
                .as_ref()
                .unwrap_err();
            assert!(
                error.contains(expected),
                "expected `{expected}` in `{error}`"
            );
        }
    }

    #[test]
    fn typed_cli_command_macro_inserts_component_and_reports_parse_errors() {
        let (app, invocation) = run_declarative(
            "test.typed.sample",
            &[("label", &["hi"]), ("count", &["7"]), ("force", &["true"])],
        );
        assert_eq!(
            app.world().get::<TypedSampleCommand>(invocation),
            Some(&TypedSampleCommand {
                label: "hi".to_string(),
                count: Some(7),
                force: true,
            })
        );

        let (app, invocation) = run_declarative("test.typed.sample", &[("count", &["7"])]);
        let error = app
            .world()
            .get::<CliResult>(invocation)
            .unwrap()
            .0
            .as_ref()
            .unwrap_err();
        assert!(error.contains("missing required argument: label"));

        let (app, invocation) = run_declarative(
            "test.typed.sample",
            &[("label", &["hi"]), ("count", &["bad"])],
        );
        let error = app
            .world()
            .get::<CliResult>(invocation)
            .unwrap()
            .0
            .as_ref()
            .unwrap_err();
        assert!(error.contains("invalid count value: bad"));
    }
}
