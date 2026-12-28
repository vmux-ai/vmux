use std::collections::BTreeMap;
use std::ffi::OsString;

use clap::builder::styling::{Color, RgbColor, Style, Styles};
use clap::builder::{OsStringValueParser, PossibleValuesParser};
use clap::error::ErrorKind;
use clap::{Arg, ArgAction, ArgMatches, Command};
use vmux_ecs::cli::CliInvocation;
use vmux_feature::cli::{CliArgumentManifest, CliCommandManifest};
#[cfg(feature = "runtime")]
use vmux_tui::{Rgb, Theme};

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

impl CliParser {
    pub(super) fn parse_with_prompter<F>(
        &self,
        arguments: Vec<OsString>,
        mut prompter: Option<F>,
    ) -> Result<CliInvocation, CliParseError>
    where
        F: FnMut(&CliArgumentManifest) -> Result<String, String>,
    {
        match self.try_parse(&arguments, false) {
            Ok((invocation, _)) => Ok(invocation),
            Err(error) => {
                if error.kind() != ErrorKind::MissingRequiredArgument {
                    return Err(CliParseError::Clap(error));
                }
                let Some(prompt_fn) = prompter.as_mut() else {
                    return Err(CliParseError::Clap(error));
                };
                let Ok((mut invocation, missing)) = self.try_parse(&arguments, true) else {
                    return Err(CliParseError::Clap(error));
                };
                if missing.is_empty() {
                    return Err(CliParseError::Clap(error));
                }
                for manifest in missing {
                    let chosen = prompt_fn(manifest).map_err(CliParseError::Canceled)?;
                    invocation
                        .arguments
                        .insert(manifest.id.clone(), vec![OsString::from(chosen)]);
                }
                Ok(invocation)
            }
        }
    }

    fn try_parse<'a>(
        &'a self,
        arguments: &[OsString],
        relaxed: bool,
    ) -> Result<(CliInvocation, Vec<&'a CliArgumentManifest>), clap::Error> {
        let mut command = Command::new("vmux")
            .version(env!("CARGO_PKG_VERSION"))
            .about("Vmux command-line interface")
            .styles(Self::help_styles())
            .arg(
                Arg::new("inspect-snapshot")
                    .long("inspect-snapshot")
                    .value_name("PATH")
                    .value_parser(OsStringValueParser::new())
                    .global(true)
                    .hide(true),
            );
        for child in &self.commands {
            command = command.subcommand(CommandBuilder::new(child, relaxed).build());
        }
        let matches = command.try_get_matches_from(arguments.iter().cloned())?;
        let Some((name, child_matches)) = matches.subcommand() else {
            return Ok((
                CliInvocation {
                    command: self.default.clone(),
                    arguments: BTreeMap::new(),
                },
                Vec::new(),
            ));
        };
        let child = self
            .commands
            .iter()
            .find(|command| command.name == name)
            .expect("Clap returned an unregistered command");
        let mut parsed = BTreeMap::new();
        let mut missing = Vec::new();
        let leaf =
            CommandBuilder::new(child, relaxed).resolve(child_matches, &mut parsed, &mut missing);
        Ok((
            CliInvocation {
                command: leaf.id.clone(),
                arguments: parsed,
            },
            missing,
        ))
    }

    fn help_styles() -> Styles {
        #[cfg(feature = "runtime")]
        let palette = {
            let p = Theme::new(vmux_tui::ThemeStore::load(), false).palette();
            [p.accent, p.primary, p.cyan, p.green, p.red].map(|c: Rgb| (c.0, c.1, c.2))
        };
        #[cfg(not(feature = "runtime"))]
        let palette = DEFAULT_HELP_PALETTE;
        let [accent, primary, cyan, green, red] =
            palette.map(|(r, g, b)| Color::Rgb(RgbColor(r, g, b)));
        Styles::styled()
            .header(Style::new().bold().fg_color(Some(accent)))
            .usage(Style::new().bold().fg_color(Some(accent)))
            .literal(Style::new().bold().fg_color(Some(primary)))
            .placeholder(Style::new().fg_color(Some(cyan)))
            .valid(Style::new().fg_color(Some(green)))
            .invalid(Style::new().bold().fg_color(Some(red)))
            .error(Style::new().bold().fg_color(Some(red)))
    }
}

struct CommandBuilder<'a> {
    manifest: &'a CliCommandManifest,
    relaxed: bool,
}

impl<'a> CommandBuilder<'a> {
    fn new(manifest: &'a CliCommandManifest, relaxed: bool) -> Self {
        Self { manifest, relaxed }
    }

    fn build(&self) -> Command {
        let manifest = self.manifest;
        let mut command = Command::new(manifest.name.clone()).hide(manifest.hidden);
        if let Some(about) = &manifest.about {
            command = command.about(about.clone());
        }
        for argument in &manifest.arguments {
            command = command.arg(ArgumentBuilder::new(argument, self.relaxed).build());
        }
        for child in &manifest.commands {
            command = command.subcommand(Self::new(child, self.relaxed).build());
        }
        if manifest.subcommand_required {
            command = command.subcommand_required(true);
        } else if !manifest.commands.is_empty() {
            command = command.subcommand_negates_reqs(true);
        }
        command
    }

    fn resolve(
        &self,
        matches: &ArgMatches,
        arguments: &mut BTreeMap<String, Vec<OsString>>,
        missing: &mut Vec<&'a CliArgumentManifest>,
    ) -> &'a CliCommandManifest {
        let command = self.manifest;
        let has_subcommand = matches.subcommand().is_some();
        for manifest in &command.arguments {
            if manifest.flag {
                if matches.get_flag(&manifest.id) {
                    arguments.insert(manifest.id.clone(), vec![OsString::from("true")]);
                }
                continue;
            }
            let values: Option<Vec<OsString>> = if manifest.values.is_empty() {
                matches
                    .get_many::<OsString>(&manifest.id)
                    .map(|iter| iter.cloned().collect())
            } else {
                matches
                    .get_many::<String>(&manifest.id)
                    .map(|iter| iter.map(OsString::from).collect())
            };
            if let Some(values) = values {
                arguments.insert(manifest.id.clone(), values);
            } else if !has_subcommand && manifest.required && manifest.default.is_none() {
                missing.push(manifest);
            }
        }
        let Some((name, child_matches)) = matches.subcommand() else {
            return command;
        };
        let child = command
            .commands
            .iter()
            .find(|child| child.name == name)
            .expect("Clap returned an unregistered nested command");
        Self::new(child, self.relaxed).resolve(child_matches, arguments, missing)
    }
}

struct ArgumentBuilder<'a> {
    manifest: &'a CliArgumentManifest,
    relaxed: bool,
}

impl<'a> ArgumentBuilder<'a> {
    fn new(manifest: &'a CliArgumentManifest, relaxed: bool) -> Self {
        Self { manifest, relaxed }
    }

    fn build(&self) -> Arg {
        let manifest = self.manifest;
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
        if manifest.required && !self.relaxed {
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
