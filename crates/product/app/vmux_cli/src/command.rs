use std::collections::BTreeSet;
use std::env;
use std::ffi::OsString;
use std::num::NonZero;
use std::thread;
use std::time::Duration;

use bevy_app::{App, AppExit, Last, Plugin, PreUpdate, Startup};
use bevy_ecs::prelude::*;
use clap::error::ErrorKind;
#[cfg(feature = "dx")]
use vmux_dx::{PackagingHookOutcome, VerifyBundleHook};
use vmux_ecs::cli::{CliInvocation, CliOutcome, CliSet, CliWake};
use vmux_manifest::cli::CliArgumentManifest;
use vmux_manifest::manifest::FeatureManifest;

use catalog::CliCatalog;
use parser::{CliParseError, CliParser, ParsedCli};
#[cfg(feature = "runtime")]
pub use post_mortem::CliPostMortem;
use prompt::{TerminalArgPrompt, TerminalPrompt};

mod catalog;
mod parser;
#[cfg(feature = "runtime")]
mod post_mortem;
mod prompt;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum CliExitSet {
    Collect,
    Dispatch,
}

#[derive(Message, Clone)]
pub(super) struct CliExitRequest(pub(super) AppExit);

pub struct CliRuntimePlugin;

impl Plugin for CliRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CliExitRequest>()
            .configure_sets(Last, (CliExitSet::Collect, CliExitSet::Dispatch).chain())
            .add_systems(Startup, seed_arguments)
            .add_systems(
                PreUpdate,
                (
                    collect_catalog.before(CliSet::Parse),
                    parse_arguments.in_set(CliSet::Parse),
                ),
            )
            .add_systems(Last, exit_with_result.in_set(CliExitSet::Collect))
            .set_runner(|mut app| {
                app.finish();
                app.cleanup();
                app.world_mut().insert_resource(CliWake::current());
                loop {
                    app.update();
                    if let Some(exit) = app.should_exit() {
                        return exit;
                    }
                    thread::park_timeout(Duration::from_secs(1));
                }
            });
        #[cfg(feature = "dx")]
        app.add_observer(verify_desktop_bundle);
        #[cfg(feature = "runtime")]
        app.add_plugins(post_mortem::PostMortemPlugin);
        #[cfg(not(feature = "runtime"))]
        app.add_systems(Last, emit_exit.in_set(CliExitSet::Dispatch));
    }
}

#[derive(Component)]
struct CliArguments(Vec<OsString>);

fn seed_arguments(existing: Query<(), With<CliArguments>>, mut commands: Commands) {
    if existing.is_empty() {
        commands.spawn(CliArguments(env::args_os().collect()));
    }
}

fn collect_catalog(
    processes: Query<Entity, (With<CliArguments>, Without<CliCatalog>)>,
    manifests: Query<&FeatureManifest>,
    mut commands: Commands,
) {
    let mut default = None;
    let mut registered = Vec::new();
    for feature in &manifests {
        let Some(manifest) = &feature.cli else {
            continue;
        };
        if let Some(candidate) = &manifest.default {
            assert!(
                default.is_none(),
                "only one default CLI command may be registered"
            );
            default = Some(candidate.clone());
        }
        registered.extend(manifest.commands.iter().cloned());
    }
    registered.sort_by(|left, right| left.name.cmp(&right.name));
    let mut names = BTreeSet::new();
    for command in &registered {
        assert!(
            names.insert(command.name.clone()),
            "duplicate CLI command: {}",
            command.name
        );
    }
    let default = default.unwrap_or_else(|| "dx.help".into());
    for entity in &processes {
        commands.entity(entity).insert(CliCatalog {
            default: default.clone(),
            commands: registered.clone(),
        });
    }
}

fn parse_arguments(
    processes: Query<(Entity, &CliArguments, &CliCatalog), Without<CliInvocation>>,
    mut exits: MessageWriter<CliExitRequest>,
    mut commands: Commands,
) {
    let terminal = TerminalPrompt::default();
    for (entity, arguments, catalog) in &processes {
        let prompter = terminal.interactive.then_some(|arg: &CliArgumentManifest| {
            String::try_from(TerminalArgPrompt(terminal, arg))
        });
        let parser = CliParser::from(catalog);
        match ParsedCli::try_from((&parser, arguments.0.as_slice(), prompter))
            .map(CliInvocation::from)
        {
            Ok(invocation) => {
                commands
                    .entity(entity)
                    .insert(invocation)
                    .remove::<CliArguments>();
            }
            Err(CliParseError::Clap(error)) => {
                let success = matches!(
                    error.kind(),
                    ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
                );
                let code = error.exit_code() as u8;
                let _ = error.print();
                exits.write(CliExitRequest(if success {
                    AppExit::Success
                } else {
                    AppExit::Error(NonZero::new(code).unwrap_or(NonZero::<u8>::MIN))
                }));
                commands.entity(entity).despawn();
            }
            Err(CliParseError::Canceled(message)) => {
                eprintln!("vmux: {message}");
                exits.write(CliExitRequest(AppExit::Error(
                    NonZero::new(130).unwrap_or(NonZero::<u8>::MIN),
                )));
                commands.entity(entity).despawn();
            }
        }
    }
}

fn exit_with_result(
    results: Query<(Entity, &CliOutcome), Added<CliOutcome>>,
    mut exits: MessageWriter<CliExitRequest>,
    mut commands: Commands,
) {
    for (entity, result) in &results {
        let exit = match &result.0 {
            Ok(0) => AppExit::Success,
            Ok(code) => AppExit::Error(NonZero::new(*code).unwrap_or(NonZero::<u8>::MIN)),
            Err(error) => {
                eprintln!("vmux: {error}");
                AppExit::error()
            }
        };
        exits.write(CliExitRequest(exit));
        commands.entity(entity).despawn();
    }
}

#[cfg(not(feature = "runtime"))]
fn emit_exit(mut requests: MessageReader<CliExitRequest>, mut exits: MessageWriter<AppExit>) {
    for request in requests.read() {
        exits.write(request.0.clone());
    }
}

#[cfg(feature = "dx")]
fn verify_desktop_bundle(
    trigger: On<VerifyBundleHook>,
    mut outcomes: Query<&mut PackagingHookOutcome>,
) {
    let event = trigger.event();
    if bool::from(&event.context.config.targets)
        && event
            .context
            .config
            .packaging
            .as_ref()
            .and_then(|pkg| pkg.cef.as_ref())
            .is_none()
        && let Ok(mut outcome) = outcomes.get_mut(event.entity)
    {
        outcome
            .errors
            .push("Vmux desktop macOS app bundle requires [packaging.cef] in vmux.toml".into());
    }
}
