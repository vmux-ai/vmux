use std::collections::BTreeMap;
use std::ffi::OsString;

use clap::builder::styling::{Color, RgbColor, Style, Styles};
use clap::builder::{OsStringValueParser, PossibleValuesParser};
use clap::{Arg, ArgAction, ArgMatches, Command};
use vmux_ecs::cli::CliInvocation;
use vmux_feature::cli::{CliArgumentManifest, CliCommandManifest};
use vmux_tui_dom::theme::{Rgb, Theme, ThemeStore};

use super::catalog::CliCatalog;

pub(super) struct CliParser<'a> {
    catalog: &'a CliCatalog,
}

impl<'a> CliParser<'a> {
    pub(super) fn new(catalog: &'a CliCatalog) -> Self {
        Self { catalog }
    }

    pub(super) fn parse(
        &self,
        arguments: impl IntoIterator<Item = OsString>,
    ) -> Result<CliInvocation, clap::Error> {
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
        for child in &self.catalog.commands {
            command = command.subcommand(CommandBuilder(child).build());
        }
        let matches = command.try_get_matches_from(arguments)?;
        let Some((name, child_matches)) = matches.subcommand() else {
            return Ok(CliInvocation {
                command: self.catalog.default.clone(),
                arguments: BTreeMap::new(),
            });
        };
        let child = self
            .catalog
            .commands
            .iter()
            .find(|command| command.name == name)
            .expect("Clap returned an unregistered command");
        let mut arguments = BTreeMap::new();
        let command = CommandBuilder(child).resolve(child_matches, &mut arguments);
        Ok(CliInvocation {
            command: command.id.clone(),
            arguments,
        })
    }

    fn help_styles() -> Styles {
        let palette = Theme::new(ThemeStore::load(), false).palette();
        let rgb = |color: Rgb| Color::Rgb(RgbColor(color.0, color.1, color.2));
        Styles::styled()
            .header(Style::new().bold().fg_color(Some(rgb(palette.accent))))
            .usage(Style::new().bold().fg_color(Some(rgb(palette.accent))))
            .literal(Style::new().bold().fg_color(Some(rgb(palette.primary))))
            .placeholder(Style::new().fg_color(Some(rgb(palette.cyan))))
            .valid(Style::new().fg_color(Some(rgb(palette.green))))
            .invalid(Style::new().bold().fg_color(Some(rgb(palette.red))))
            .error(Style::new().bold().fg_color(Some(rgb(palette.red))))
    }
}

struct CommandBuilder<'a>(&'a CliCommandManifest);

impl<'a> CommandBuilder<'a> {
    fn build(&self) -> Command {
        let manifest = self.0;
        let mut command = Command::new(manifest.name.clone()).hide(manifest.hidden);
        if let Some(about) = &manifest.about {
            command = command.about(about.clone());
        }
        for argument in &manifest.arguments {
            command = command.arg(ArgumentBuilder(argument).build());
        }
        for child in &manifest.commands {
            command = command.subcommand(Self(child).build());
        }
        if manifest.subcommand_required {
            command = command.subcommand_required(true);
        }
        command
    }

    fn resolve(
        &self,
        matches: &ArgMatches,
        arguments: &mut BTreeMap<String, Vec<OsString>>,
    ) -> &'a CliCommandManifest {
        let command = self.0;
        for manifest in &command.arguments {
            if manifest.flag {
                if matches.get_flag(&manifest.id) {
                    arguments.insert(manifest.id.clone(), vec![OsString::from("true")]);
                }
                continue;
            }
            if manifest.values.is_empty() {
                let Some(values) = matches.get_many::<OsString>(&manifest.id) else {
                    continue;
                };
                arguments.insert(manifest.id.clone(), values.cloned().collect());
            } else {
                let Some(values) = matches.get_many::<String>(&manifest.id) else {
                    continue;
                };
                arguments.insert(manifest.id.clone(), values.map(OsString::from).collect());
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
        Self(child).resolve(child_matches, arguments)
    }
}

struct ArgumentBuilder<'a>(&'a CliArgumentManifest);

impl ArgumentBuilder<'_> {
    fn build(&self) -> Arg {
        let manifest = self.0;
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
        if manifest.required {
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
