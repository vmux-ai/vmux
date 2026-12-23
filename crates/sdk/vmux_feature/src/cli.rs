use std::fmt;

use ron::value::RawValue;
use serde::Deserialize;
use serde::de::DeserializeOwned;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliManifestError {
    InvalidProviders(String),
}

impl fmt::Display for CliManifestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidProviders(detail) => formatter.write_str(detail),
        }
    }
}

impl std::error::Error for CliManifestError {}

#[cfg(feature = "ecs")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliCommandParseError {
    MissingArgument(&'static str),
    InvalidValue {
        argument: &'static str,
        value: String,
    },
    Custom(String),
}

#[cfg(feature = "ecs")]
impl fmt::Display for CliCommandParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingArgument(name) => write!(formatter, "missing required argument: {name}"),
            Self::InvalidValue { argument, value } => {
                write!(formatter, "invalid {argument} value: {value}")
            }
            Self::Custom(detail) => formatter.write_str(detail),
        }
    }
}

#[cfg(feature = "ecs")]
impl std::error::Error for CliCommandParseError {}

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
    pub fn providers<T: DeserializeOwned>(&self) -> Result<Option<T>, CliManifestError> {
        self.providers
            .as_deref()
            .map(|value| {
                ron::Options::default()
                    .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
                    .from_str(value.get_ron())
            })
            .transpose()
            .map_err(|error| CliManifestError::InvalidProviders(error.to_string()))
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        Self::validate_commands(&self.commands)
    }

    fn validate_commands(commands: &[CliCommandManifest]) -> Result<(), String> {
        for command in commands {
            if let Some(tool) = &command.tool
                && tool.trim().is_empty()
            {
                return Err(format!("CLI command {} has empty tool binding", command.id));
            }
            if command.default_timeout_secs == Some(0) {
                return Err(format!(
                    "CLI command {} default_timeout_secs must be at least 1",
                    command.id
                ));
            }
            let (mut out_files, mut payloads, mut timeouts, mut input_files, mut raw_flags) =
                (0usize, 0usize, 0usize, 0usize, 0usize);
            for argument in &command.arguments {
                if let Some(tool_arg) = &argument.tool_arg
                    && tool_arg.trim().is_empty()
                {
                    return Err(format!(
                        "CLI command {} argument {} has empty tool_arg",
                        command.id, argument.id
                    ));
                }
                match argument.transform {
                    CliArgTransform::OutFilePath => out_files += 1,
                    CliArgTransform::JsonPayload => payloads += 1,
                    CliArgTransform::TimeoutSecs => timeouts += 1,
                    CliArgTransform::InputFile => input_files += 1,
                    CliArgTransform::RawStringFlag => raw_flags += 1,
                    _ => {}
                }
            }
            if out_files > 1 || payloads > 1 || timeouts > 1 || input_files > 1 || raw_flags > 1 {
                return Err(format!(
                    "CLI command {} declares duplicate singleton argument transform",
                    command.id
                ));
            }
            Self::validate_commands(&command.commands)?;
        }
        Ok(())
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
    #[serde(default)]
    pub default_timeout_secs: Option<u64>,
    #[serde(default)]
    pub command_fallback: bool,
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

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
pub enum CliArgTransform {
    #[default]
    None,
    AbsPath,
    OutFilePath,
    FileOrStdin,
    InputFile,
    JsonPayload,
    JsonOrString,
    RawStringFlag,
    TimeoutSecs,
    Omit,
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
    #[serde(default)]
    pub transform: CliArgTransform,
}

#[cfg(feature = "ecs")]
pub trait CliCommandInput: bevy_ecs::prelude::Component + Sized {
    const COMMAND: &'static str;
    const REGISTRATION: CliCommandRegistration = CliCommandRegistration {
        command: Self::COMMAND,
        insert: Self::insert_parsed,
    };

    fn parse_invocation(
        invocation: &vmux_ecs::cli::CliInvocation,
    ) -> Result<Self, CliCommandParseError>;

    fn insert_parsed(
        entity: bevy_ecs::prelude::Entity,
        invocation: &vmux_ecs::cli::CliInvocation,
        commands: &mut bevy_ecs::prelude::Commands,
    ) -> Result<(), CliCommandParseError> {
        let parsed = Self::parse_invocation(invocation)?;
        commands.entity(entity).insert(parsed);
        Ok(())
    }
}

#[cfg(feature = "ecs")]
#[derive(Clone, Copy)]
pub struct CliCommandRegistration {
    pub command: &'static str,
    pub insert: fn(
        bevy_ecs::prelude::Entity,
        &vmux_ecs::cli::CliInvocation,
        &mut bevy_ecs::prelude::Commands,
    ) -> Result<(), CliCommandParseError>,
}

#[cfg(feature = "ecs")]
#[derive(bevy_ecs::prelude::Component, Clone, Copy)]
pub struct RegisteredCliCommand {
    pub command: &'static str,
    pub decode: bevy_ecs::system::SystemId<
        bevy_ecs::prelude::In<(bevy_ecs::prelude::Entity, vmux_ecs::cli::CliInvocation)>,
    >,
}

#[cfg(feature = "ecs")]
#[derive(bevy_ecs::prelude::Component, Clone, Debug, PartialEq, Eq)]
pub struct CliCommandDecodeError(pub String);

#[cfg(feature = "ecs")]
pub trait CliCommandAppExt {
    fn register_cli_command<T: CliCommandInput>(&mut self) -> &mut Self;
    fn register_cli_command_entry(&mut self, registration: CliCommandRegistration) -> &mut Self;
}

#[cfg(feature = "ecs")]
impl CliCommandAppExt for bevy_app::App {
    fn register_cli_command<T: CliCommandInput>(&mut self) -> &mut Self {
        self.register_cli_command_entry(T::REGISTRATION)
    }

    fn register_cli_command_entry(&mut self, registration: CliCommandRegistration) -> &mut Self {
        let already_registered = self
            .world_mut()
            .query::<&RegisteredCliCommand>()
            .iter(self.world())
            .any(|entry| entry.command == registration.command);
        if !already_registered {
            let insert = registration.insert;
            let decode = self.world_mut().register_system(
                move |bevy_ecs::prelude::In((entity, invocation)): bevy_ecs::prelude::In<(
                    bevy_ecs::prelude::Entity,
                    vmux_ecs::cli::CliInvocation,
                )>,
                      mut commands: bevy_ecs::prelude::Commands| {
                    if let Err(error) = insert(entity, &invocation, &mut commands) {
                        commands
                            .entity(entity)
                            .insert(CliCommandDecodeError(error.to_string()));
                    }
                },
            );
            self.world_mut().spawn((
                bevy_ecs::prelude::Name::new(registration.command),
                RegisteredCliCommand {
                    command: registration.command,
                    decode,
                },
            ));
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::FeatureManifest;

    #[test]
    fn parses_nested_command_manifest() {
        let manifest = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str::<CliManifest>(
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
    fn parses_implicit_some_cli_manifest_identically_to_explicit_some() {
        let explicit = FeatureManifest::try_parse(
            r#"(
                cli: Some((
                    default: Some("app.open"),
                    commands: [(
                        id: "agent.sample.run",
                        name: "run",
                        about: Some("Run sample"),
                        tool: Some("sample_run"),
                        default_timeout_secs: Some(30),
                        arguments: [(
                            id: "out",
                            long: Some("out"),
                            short: Some('o'),
                            value_name: Some("PATH"),
                            default: Some("out.txt"),
                            index: Some(1),
                            help: Some("Output file"),
                            tool_arg: Some("output"),
                        )],
                    )],
                )),
            )"#,
        )
        .unwrap();
        let implicit = FeatureManifest::try_parse(
            r#"(
                cli: (
                    default: "app.open",
                    commands: [(
                        id: "agent.sample.run",
                        name: "run",
                        about: "Run sample",
                        tool: "sample_run",
                        default_timeout_secs: 30,
                        arguments: [(
                            id: "out",
                            long: "out",
                            short: 'o',
                            value_name: "PATH",
                            default: "out.txt",
                            index: 1,
                            help: "Output file",
                            tool_arg: "output",
                        )],
                    )],
                ),
            )"#,
        )
        .unwrap();
        assert_eq!(explicit.cli, implicit.cli);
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
        assert_eq!(command.arguments[4].transform, CliArgTransform::None);
    }

    #[test]
    fn parses_declarative_transforms_and_timeout_metadata() {
        let manifest = FeatureManifest::try_parse(
            r#"(
                cli: Some((
                    commands: [(
                        id: "agent.sample.run",
                        name: "run",
                        tool: Some("sample_run"),
                        default_timeout_secs: Some(600),
                        command_fallback: true,
                        arguments: [
                            (id: "path", transform: AbsPath),
                            (id: "out", long: Some("out"), transform: OutFilePath),
                            (id: "timeout", long: Some("timeout"), arg_type: Uint, transform: TimeoutSecs),
                            (id: "content", transform: FileOrStdin),
                            (id: "file", long: Some("file"), transform: InputFile),
                            (id: "value", transform: JsonOrString),
                            (id: "string", long: Some("string"), flag: true, transform: RawStringFlag),
                        ],
                    )],
                )),
            )"#,
        )
        .unwrap();
        let command = &manifest.cli.unwrap().commands[0];
        assert_eq!(command.default_timeout_secs, Some(600));
        assert!(command.command_fallback);
        assert_eq!(command.arguments[0].transform, CliArgTransform::AbsPath);
        assert_eq!(command.arguments[1].transform, CliArgTransform::OutFilePath);
        assert_eq!(command.arguments[2].transform, CliArgTransform::TimeoutSecs);
        assert_eq!(command.arguments[3].transform, CliArgTransform::FileOrStdin);
        assert_eq!(command.arguments[4].transform, CliArgTransform::InputFile);
        assert_eq!(
            command.arguments[5].transform,
            CliArgTransform::JsonOrString
        );
        assert_eq!(
            command.arguments[6].transform,
            CliArgTransform::RawStringFlag
        );
    }

    #[test]
    fn rejects_zero_timeout_and_duplicate_singleton_transforms() {
        assert!(
            FeatureManifest::try_parse(
                r#"(
                    cli: Some((
                        commands: [(
                            id: "agent.bad_timeout",
                            name: "bad",
                            tool: Some("ok"),
                            default_timeout_secs: Some(0),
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
                            id: "agent.dup_out",
                            name: "dup",
                            tool: Some("ok"),
                            arguments: [
                                (id: "a", transform: OutFilePath),
                                (id: "b", transform: OutFilePath),
                            ],
                        )],
                    )),
                )"#,
            )
            .is_err()
        );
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
