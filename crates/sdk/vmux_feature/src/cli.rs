use ron::value::RawValue;
use serde::Deserialize;
use serde::de::DeserializeOwned;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct CliManifest {
    #[serde(default)]
    pub default: Option<String>,
    #[serde(default)]
    pub commands: Vec<CliCommandManifest>,
    #[serde(default)]
    providers: Option<Box<RawValue>>,
}

impl CliManifest {
    pub fn providers<T: DeserializeOwned>(&self) -> Result<Option<T>, String> {
        self.providers
            .as_deref()
            .map(|value| ron::from_str(value.get_ron()))
            .transpose()
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct CliCommandManifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub arguments: Vec<CliArgumentManifest>,
    #[serde(default)]
    pub commands: Vec<CliCommandManifest>,
    #[serde(default)]
    pub subcommand_required: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub tool: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
pub enum CliArgType {
    #[default]
    String,
    Int,
    Uint,
    Bool,
    Flag,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct CliArgumentManifest {
    pub id: String,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub long: Option<String>,
    #[serde(default)]
    pub short: Option<char>,
    #[serde(default)]
    pub value_name: Option<String>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default: Option<String>,
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default)]
    pub flag: bool,
    #[serde(default)]
    pub index: Option<usize>,
    #[serde(default)]
    pub trailing: bool,
    #[serde(default)]
    pub multiple: bool,
    #[serde(default)]
    pub allow_hyphen_values: bool,
    #[serde(default)]
    pub global: bool,
    #[serde(default)]
    pub help: Option<String>,
    #[serde(default)]
    pub arg_type: CliArgType,
    #[serde(default)]
    pub tool_arg: Option<String>,
}

#[cfg(feature = "ecs")]
pub trait CliCommandInput: bevy_ecs::prelude::Component + Sized {
    const COMMAND: &'static str;

    fn parse_invocation(invocation: &vmux_ecs::cli::CliInvocation) -> Result<Self, String>;

    fn insert_parsed(
        entity: bevy_ecs::prelude::Entity,
        invocation: &vmux_ecs::cli::CliInvocation,
        commands: &mut bevy_ecs::prelude::Commands,
    ) -> Result<(), String> {
        let parsed = Self::parse_invocation(invocation)?;
        commands.entity(entity).insert(parsed);
        Ok(())
    }
}

#[cfg(feature = "ecs")]
#[derive(bevy_ecs::prelude::Component, Clone, Copy)]
pub struct CliCommandRegistration {
    pub command: &'static str,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub insert: fn(
        bevy_ecs::prelude::Entity,
        &vmux_ecs::cli::CliInvocation,
        &mut bevy_ecs::prelude::Commands,
    ) -> Result<(), String>,
}

#[cfg(feature = "ecs")]
inventory::collect!(CliCommandRegistration);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::FeatureManifest;

    #[test]
    fn parses_nested_command_manifest() {
        let manifest = ron::from_str::<CliManifest>(
            r#"(
                default: Some("app.open"),
                commands: [(
                    id: "tool",
                    name: "tools",
                    commands: [(
                        id: "tool.import.npm",
                        name: "npm",
                        arguments: [(
                            id: "path",
                            index: Some(1),
                        )],
                    )],
                )],
            )"#,
        )
        .unwrap();

        assert_eq!(manifest.default.as_deref(), Some("app.open"));
        assert_eq!(manifest.commands[0].commands[0].id, "tool.import.npm");
        assert_eq!(manifest.commands[0].commands[0].tool, None);
        assert_eq!(
            manifest.commands[0].commands[0].arguments[0].arg_type,
            CliArgType::String
        );
        assert_eq!(manifest.commands[0].commands[0].arguments[0].tool_arg, None);
    }

    #[test]
    fn parses_cli_from_feature_manifest() {
        let manifest = FeatureManifest::parse(
            r#"(
                cli: Some((
                    commands: [(id: "tool", name: "tools")],
                )),
            )"#,
        );

        assert_eq!(manifest.cli.unwrap().commands[0].id, "tool");
    }

    #[test]
    fn parses_declarative_tool_binding_and_typed_arguments() {
        let manifest = FeatureManifest::try_parse(
            r#"(
                cli: Some((
                    commands: [(
                        id: "agent.browser.scroll",
                        name: "scroll",
                        tool: Some("browser_scroll"),
                        arguments: [
                            (id: "delta", long: Some("delta"), arg_type: Int),
                            (id: "ref", long: Some("ref"), arg_type: Uint),
                            (id: "clear", long: Some("clear"), flag: true, arg_type: Flag),
                            (id: "pane", long: Some("pane"), tool_arg: Some("target")),
                            (id: "strict", long: Some("strict"), arg_type: Bool),
                        ],
                    )],
                )),
            )"#,
        )
        .unwrap();
        let command = &manifest.cli.unwrap().commands[0];
        assert_eq!(command.tool.as_deref(), Some("browser_scroll"));
        assert_eq!(command.arguments[0].arg_type, CliArgType::Int);
        assert_eq!(command.arguments[1].arg_type, CliArgType::Uint);
        assert_eq!(command.arguments[2].arg_type, CliArgType::Flag);
        assert_eq!(command.arguments[3].arg_type, CliArgType::String);
        assert_eq!(command.arguments[3].tool_arg.as_deref(), Some("target"));
        assert_eq!(command.arguments[4].arg_type, CliArgType::Bool);
    }

    #[test]
    fn rejects_empty_declarative_tool_or_tool_arg() {
        assert!(
            FeatureManifest::try_parse(
                r#"(
                    cli: Some((
                        commands: [(
                            id: "agent.bad",
                            name: "bad",
                            tool: Some("   "),
                        )],
                    )),
                )"#,
            )
            .is_err()
        );
        assert!(
            FeatureManifest::try_parse(
                r#"(
                    cli: Some((
                        commands: [(
                            id: "agent.bad",
                            name: "bad",
                            tool: Some("ok_tool"),
                            arguments: [(id: "x", tool_arg: Some(""))],
                        )],
                    )),
                )"#,
            )
            .is_err()
        );
    }
}
