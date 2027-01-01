use std::collections::BTreeMap;
use std::ffi::OsString;

use clap::builder::styling::{Color, RgbColor, Style, Styles};
use clap::builder::{OsStringValueParser, PossibleValuesParser};
use clap::error::ErrorKind;
use clap::{Arg, ArgAction, ArgMatches, Command};
use vmux_ecs::cli::CliInvocation;
use vmux_manifest::cli::{CliArgumentManifest, CliCommandManifest};
#[cfg(feature = "runtime")]
use vmux_tui::{Rgb, Theme, ThemePreset, ThemeStore};

use super::catalog::CliCatalog;

#[cfg(not(feature = "runtime"))]
const DEFAULT_HELP_PALETTE: [(u8, u8, u8); 5] = [
    (210, 168, 255),
    (88, 166, 255),
    (86, 212, 221),
    (86, 211, 100),
    (255, 123, 114),
];

pub(super) enum CliParseError {
    Clap(clap::Error),
    Canceled(String),
}

pub(super) struct CliParser {
    default: String,
    commands: Vec<CliCommandManifest>,
}

impl From<&CliCatalog> for CliParser {
    fn from(catalog: &CliCatalog) -> Self {
        Self {
            default: catalog.default.clone(),
            commands: catalog.commands.clone(),
        }
    }
}

pub(super) struct ParsedCli<'a> {
    default: &'a str,
    leaf: Option<&'a CliCommandManifest>,
    arguments: BTreeMap<String, Vec<OsString>>,
    missing: Vec<&'a CliArgumentManifest>,
}

impl<'a, F> TryFrom<(&'a CliParser, &'a [OsString], Option<F>)> for ParsedCli<'a>
where
    F: FnMut(&CliArgumentManifest) -> Result<String, String>,
{
    type Error = CliParseError;

    fn try_from(
        (parser, arguments, mut prompter): (&'a CliParser, &'a [OsString], Option<F>),
    ) -> Result<Self, Self::Error> {
        match Self::try_from((parser, arguments, false)) {
            Ok(parsed) => Ok(parsed),
            Err(error) => {
                if error.kind() != ErrorKind::MissingRequiredArgument {
                    return Err(CliParseError::Clap(error));
                }
                let Some(prompt_fn) = prompter.as_mut() else {
                    return Err(CliParseError::Clap(error));
                };
                let Ok(mut parsed) = Self::try_from((parser, arguments, true)) else {
                    return Err(CliParseError::Clap(error));
                };
                if parsed.missing.is_empty() {
                    return Err(CliParseError::Clap(error));
                }
                for manifest in parsed.missing.drain(..) {
                    let chosen = prompt_fn(manifest).map_err(CliParseError::Canceled)?;
                    parsed
                        .arguments
                        .insert(manifest.id.clone(), vec![OsString::from(chosen)]);
                }
                Ok(parsed)
            }
        }
    }
}

impl From<ParsedCli<'_>> for CliInvocation {
    fn from(parsed: ParsedCli<'_>) -> Self {
        Self {
            command: parsed
                .leaf
                .map_or_else(|| parsed.default.to_owned(), |leaf| leaf.id.clone()),
            arguments: parsed.arguments,
        }
    }
}

impl<'a> TryFrom<(&'a CliParser, &'a [OsString], bool)> for ParsedCli<'a> {
    type Error = clap::Error;

    fn try_from(
        (parser, arguments, relaxed): (&'a CliParser, &'a [OsString], bool),
    ) -> Result<Self, Self::Error> {
        #[cfg(feature = "runtime")]
        let palette = {
            let p = Theme::from((ThemePreset::from(ThemeStore::default()), false)).palette;
            [p.accent, p.primary, p.cyan, p.green, p.red].map(|c: Rgb| (c.0, c.1, c.2))
        };
        #[cfg(not(feature = "runtime"))]
        let palette = DEFAULT_HELP_PALETTE;
        let [accent, primary, cyan, green, red] =
            palette.map(|(r, g, b)| Color::Rgb(RgbColor(r, g, b)));
        let styles = Styles::styled()
            .header(Style::new().bold().fg_color(Some(accent)))
            .usage(Style::new().bold().fg_color(Some(accent)))
            .literal(Style::new().bold().fg_color(Some(primary)))
            .placeholder(Style::new().fg_color(Some(cyan)))
            .valid(Style::new().fg_color(Some(green)))
            .invalid(Style::new().bold().fg_color(Some(red)))
            .error(Style::new().bold().fg_color(Some(red)));

        let mut command = Command::new("vmux")
            .version(env!("CARGO_PKG_VERSION"))
            .about("Vmux command-line interface")
            .styles(styles)
            .arg(
                Arg::new("inspect-snapshot")
                    .long("inspect-snapshot")
                    .value_name("PATH")
                    .value_parser(OsStringValueParser::new())
                    .global(true)
                    .hide(true),
            );
        for child in &parser.commands {
            command = command.subcommand(Command::from(CommandBuilder {
                manifest: child,
                relaxed,
            }));
        }
        let matches = command.try_get_matches_from(arguments.iter().cloned())?;
        let Some((name, child_matches)) = matches.subcommand() else {
            return Ok(Self {
                default: parser.default.as_str(),
                leaf: None,
                arguments: BTreeMap::new(),
                missing: Vec::new(),
            });
        };
        let Some(child) = parser.commands.iter().find(|command| command.name == name) else {
            return Err(clap::Error::raw(
                ErrorKind::InvalidSubcommand,
                format!("unregistered command: {name}"),
            ));
        };
        let resolved = ResolvedCommand::try_from((child, child_matches))?;
        Ok(Self {
            default: parser.default.as_str(),
            leaf: Some(resolved.leaf),
            arguments: resolved.arguments,
            missing: resolved.missing,
        })
    }
}

struct ResolvedCommand<'a> {
    leaf: &'a CliCommandManifest,
    arguments: BTreeMap<String, Vec<OsString>>,
    missing: Vec<&'a CliArgumentManifest>,
}

impl<'a> TryFrom<(&'a CliCommandManifest, &ArgMatches)> for ResolvedCommand<'a> {
    type Error = clap::Error;

    fn try_from(
        (root, root_matches): (&'a CliCommandManifest, &ArgMatches),
    ) -> Result<Self, Self::Error> {
        let mut current = root;
        let mut current_matches = root_matches;
        let mut arguments = BTreeMap::new();
        let mut missing = Vec::new();
        loop {
            let has_subcommand = current_matches.subcommand().is_some();
            for manifest in &current.arguments {
                if manifest.flag {
                    if current_matches.get_flag(&manifest.id) {
                        arguments.insert(manifest.id.clone(), vec![OsString::from("true")]);
                    }
                    continue;
                }
                let values: Option<Vec<OsString>> = if manifest.values.is_empty() {
                    current_matches
                        .get_many::<OsString>(&manifest.id)
                        .map(|iter| iter.cloned().collect())
                } else {
                    current_matches
                        .get_many::<String>(&manifest.id)
                        .map(|iter| iter.map(OsString::from).collect())
                };
                if let Some(values) = values {
                    arguments.insert(manifest.id.clone(), values);
                } else if !has_subcommand && manifest.required && manifest.default.is_none() {
                    missing.push(manifest);
                }
            }
            let Some((name, child_matches)) = current_matches.subcommand() else {
                return Ok(Self {
                    leaf: current,
                    arguments,
                    missing,
                });
            };
            let Some(child) = current.commands.iter().find(|child| child.name == name) else {
                return Err(clap::Error::raw(
                    ErrorKind::InvalidSubcommand,
                    format!("unregistered nested command: {name}"),
                ));
            };
            current = child;
            current_matches = child_matches;
        }
    }
}

struct CommandBuilder<'a> {
    manifest: &'a CliCommandManifest,
    relaxed: bool,
}

impl From<CommandBuilder<'_>> for Command {
    fn from(builder: CommandBuilder<'_>) -> Self {
        let manifest = builder.manifest;
        let mut command = Command::new(manifest.name.clone()).hide(manifest.hidden);
        if let Some(about) = &manifest.about {
            command = command.about(about.clone());
        }
        for argument in &manifest.arguments {
            command = command.arg(Arg::from(ArgumentBuilder {
                manifest: argument,
                relaxed: builder.relaxed,
            }));
        }
        for child in &manifest.commands {
            command = command.subcommand(Command::from(CommandBuilder {
                manifest: child,
                relaxed: builder.relaxed,
            }));
        }
        if manifest.subcommand_required {
            command = command.subcommand_required(true);
        } else if !manifest.commands.is_empty() {
            command = command.subcommand_negates_reqs(true);
        }
        command
    }
}

struct ArgumentBuilder<'a> {
    manifest: &'a CliArgumentManifest,
    relaxed: bool,
}

impl From<ArgumentBuilder<'_>> for Arg {
    fn from(builder: ArgumentBuilder<'_>) -> Self {
        let manifest = builder.manifest;
        let mut argument = Arg::new(manifest.id.clone()).hide(manifest.hidden);
        if let Some(long) = &manifest.long {
            argument = argument.long(long.clone());
        }
        if let Some(short) = manifest.short {
            argument = argument.short(short);
        }
        if let Some(value_name) = &manifest.value_name {
            argument = argument.value_name(value_name.clone());
        }
        if let Some(index) = manifest.index {
            argument = argument.index(index);
        }
        if manifest.trailing {
            argument = argument.num_args(0..).last(true);
        } else if manifest.multiple {
            if manifest.index.is_some() {
                argument = argument.num_args(1..);
            } else {
                argument = argument.action(ArgAction::Append);
            }
        }
        if manifest.allow_hyphen_values {
            argument = argument.allow_hyphen_values(true);
        }
        if manifest.global {
            argument = argument.global(true);
        }
        if manifest.required && !builder.relaxed {
            argument = argument.required(true);
        }
        if let Some(default) = &manifest.default {
            argument = argument.default_value(default.clone());
        }
        if !manifest.values.is_empty() {
            argument = argument.value_parser(PossibleValuesParser::new(manifest.values.clone()));
        } else if !manifest.flag {
            argument = argument.value_parser(OsStringValueParser::new());
        }
        if manifest.flag {
            argument = argument.action(ArgAction::SetTrue);
        }
        if let Some(help) = &manifest.help {
            argument = argument.help(help.clone());
        }
        argument
    }
}
