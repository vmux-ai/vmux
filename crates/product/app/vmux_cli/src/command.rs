use std::collections::BTreeSet;
use std::ffi::OsString;
use std::num::NonZero;
#[cfg(feature = "runtime")]
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy_app::{App, AppExit, First, Last, Plugin, PreUpdate};
use bevy_ecs::prelude::*;
use clap::error::ErrorKind;
use vmux_ecs::cli::{CliInvocation, CliOutcome, CliSet, CliWake};
use vmux_feature::manifest::FeatureManifest;

use catalog::CliCatalog;
use parser::{CliParseError, CliParser};
use prompt::TerminalPrompt;

mod catalog;
mod parser;
mod prompt;

pub struct CliRuntimePlugin;

impl Plugin for CliRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(First, collect_catalog)
            .add_systems(PreUpdate, parse_arguments.in_set(CliSet::Parse))
            .add_systems(Last, exit_with_result)
            .set_runner(|app| CliRunner(app).run());
    }
}

#[cfg(feature = "runtime")]
#[derive(Component)]
pub struct CliPostMortem(pub PathBuf);

struct CliRunner(App);

impl CliRunner {
    fn run(mut self) -> AppExit {
        self.0.finish();
        self.0.cleanup();
        self.0.world_mut().insert_resource(CliWake::current());
        let has_args = {
            let world = self.0.world_mut();
            world.query::<&CliArguments>().iter(world).next().is_some()
        };
        if !has_args {
            self.0
                .world_mut()
                .spawn(CliArguments(std::env::args_os().collect()));
        }
        loop {
            self.0.update();
            if let Some(exit) = self.0.should_exit() {
                #[cfg(feature = "runtime")]
                PostMortemCapture(&mut self.0).write_if_requested();
                return exit;
            }
            std::thread::park_timeout(Duration::from_secs(1));
        }
    }
}

#[cfg(feature = "runtime")]
struct PostMortemCapture<'a>(&'a mut App);

#[cfg(feature = "runtime")]
impl PostMortemCapture<'_> {
    fn write_if_requested(&mut self) {
        let found = {
            let world = self.0.world_mut();
            world
                .query::<(Entity, &CliPostMortem)>()
                .iter(world)
                .next()
                .map(|(entity, snapshot)| (entity, snapshot.0.clone()))
        };
        if let Some((entity, path)) = found {
            self.0
                .world_mut()
                .entity_mut(entity)
                .remove::<CliPostMortem>();
            self.write(&path);
        }
    }

    fn write(&mut self, path: &Path) {
        let correlation_id = 0x504d_0001;
        self.0
            .world_mut()
            .write_message(vmux_inspect::InspectRuntimesRequest { correlation_id });
        self.0
            .world_mut()
            .write_message(vmux_inspect::InspectGraphRequest { correlation_id });
        self.0
            .world_mut()
            .write_message(vmux_inspect::InspectSnapshotCaptureRequest {
                correlation_id,
                label: Some("postmortem".to_string()),
            });
        self.0
            .world_mut()
            .write_message(vmux_inspect::InspectTraceQueryRequest {
                correlation_id,
                query: vmux_api::inspect::TraceQuery::default(),
            });
        self.0.update();
        let runtime = self
            .0
            .world_mut()
            .resource_mut::<bevy_ecs::message::Messages<vmux_inspect::InspectRuntimesResponse>>()
            .drain()
            .find(|resp| resp.correlation_id == correlation_id)
            .and_then(|resp| resp.runtimes.into_iter().next())
            .unwrap_or_else(|| {
                vmux_api::inspect::RuntimeTargetRow::from(
                    &vmux_inspect::RuntimeIdentity::local_cli(),
                )
            });
        let graph = self
            .0
            .world_mut()
            .resource_mut::<bevy_ecs::message::Messages<vmux_inspect::InspectGraphResponse>>()
            .drain()
            .find(|resp| resp.correlation_id == correlation_id)
            .map(|resp| resp.graph)
            .unwrap_or_default();
        let trace = self
            .0
            .world_mut()
            .resource_mut::<bevy_ecs::message::Messages<vmux_inspect::InspectTraceQueryResponse>>()
            .drain()
            .find(|resp| resp.correlation_id == correlation_id)
            .map(|resp| resp.page)
            .unwrap_or_default();
        let snap_id = self
            .0
            .world_mut()
            .resource_mut::<bevy_ecs::message::Messages<vmux_inspect::InspectSnapshotCaptured>>()
            .drain()
            .find(|resp| resp.correlation_id == correlation_id)
            .and_then(|resp| resp.result.ok())
            .map(|summary| summary.id);
        let snapshot = if let Some(id) = snap_id {
            self.0
                .world_mut()
                .write_message(vmux_inspect::InspectDiffPrepareRequest {
                    correlation_id,
                    before_id: id.clone(),
                    after_id: Some(id),
                    live: false,
                });
            self.0.update();
            self.0
                .world_mut()
                .resource_mut::<bevy_ecs::message::Messages<vmux_inspect::InspectDiffPrepared>>()
                .drain()
                .find(|resp| resp.correlation_id == correlation_id)
                .and_then(|resp| resp.result.ok())
                .map(|(before, _)| (*before).clone())
                .unwrap_or_default()
        } else {
            vmux_api::inspect::SnapshotData::default()
        };
        let archive = vmux_inspect::PostMortemArchive::from_parts(runtime, graph, snapshot, trace);
        if let Ok(bytes) = Vec::<u8>::try_from(&archive) {
            let _ = vmux_path::AtomicFile::write_private(path, &bytes);
        }
    }
}

#[derive(Component)]
struct CliArguments(Vec<OsString>);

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
    mut exits: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    let terminal = TerminalPrompt::detect();
    for (entity, arguments, catalog) in &processes {
        let prompter =
            terminal
                .is_interactive()
                .then_some(|arg: &vmux_feature::cli::CliArgumentManifest| {
                    terminal.prompt_argument(arg)
                });
        match CliParser::from(catalog).parse_with_prompter(arguments.0.clone(), prompter) {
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
                exits.write(if success {
                    AppExit::Success
                } else {
                    AppExit::Error(NonZero::new(code).unwrap_or(NonZero::<u8>::MIN))
                });
                commands.entity(entity).despawn();
            }
            Err(CliParseError::Canceled(message)) => {
                eprintln!("vmux: {message}");
                exits.write(AppExit::Error(NonZero::<u8>::new(130).unwrap()));
                commands.entity(entity).despawn();
            }
        }
    }
}

fn exit_with_result(
    results: Query<(Entity, &CliOutcome), Added<CliOutcome>>,
    mut exits: MessageWriter<AppExit>,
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
        exits.write(exit);
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Parsed {
        app: App,
        entity: Entity,
    }

    impl Parsed {
        fn new(arguments: &[&str]) -> Self {
            let mut app = App::new();
            app.add_plugins(CliRuntimePlugin);
            app.world_mut().spawn(FeatureManifest::parse(include_str!(
                "../../../../sdk/vmux_dx/src/vmux.ron"
            )));
            let entity = app
                .world_mut()
                .spawn(CliArguments(arguments.iter().map(OsString::from).collect()))
                .id();
            app.update();
            Self { app, entity }
        }

        fn invocation(&self) -> &CliInvocation {
            self.app
                .world()
                .get::<CliInvocation>(self.entity)
                .expect("valid CLI input must become canonical intent")
        }
    }

    #[test]
    fn desktop_spelling_preserves_the_positional_branch_and_launch_options() {
        let parsed = Parsed::new(&[
            "vmux",
            "desktop",
            "onboarding",
            "--profile",
            "fresh",
            "-p",
            "local",
        ]);
        let invocation = parsed.invocation();
        assert_eq!(invocation.command, "dx.desktop");
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((invocation, "branch")).0,
            Some("onboarding")
        );
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((invocation, "build-profile")).0,
            Some("local")
        );
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((invocation, "profile")).0,
            Some("fresh")
        );
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((invocation, "platform")).0,
            None
        );
    }

    #[test]
    fn desktop_omits_a_branch_instead_of_implicitly_selecting_main() {
        let current = Parsed::new(&["vmux", "desktop"]);
        let explicit = Parsed::new(&["vmux", "desktop", "main"]);
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((current.invocation(), "branch")).0,
            None
        );
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((explicit.invocation(), "branch")).0,
            Some("main")
        );
        assert_eq!(current.invocation().command, explicit.invocation().command);
    }

    #[test]
    fn desktop_does_not_accept_a_different_platform() {
        let parsed = Parsed::new(&["vmux", "desktop", "--platform", "ios"]);
        assert!(
            parsed
                .app
                .world()
                .get::<CliInvocation>(parsed.entity)
                .is_none()
        );
        let existing = Parsed::new(&["vmux", "run", "--platform", "ios"]);
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((existing.invocation(), "platform")).0,
            Some("ios")
        );
    }

    #[test]
    fn desktop_and_run_accept_the_no_build_flag() {
        for command in ["desktop", "run"] {
            let default = Parsed::new(&["vmux", command, "main", "-p", "local"]);
            assert!(!vmux_ecs::cli::CliFlag::from((default.invocation(), "no-build")).0);
            let strict = Parsed::new(&["vmux", command, "main", "-p", "local", "--no-build"]);
            assert!(vmux_ecs::cli::CliFlag::from((strict.invocation(), "no-build")).0);
        }
    }

    #[test]
    fn inspect_snapshot_flag_parses_cleanly_with_subcommands() {
        let before = Parsed::new(&[
            "vmux",
            "--inspect-snapshot",
            "/tmp/s.bin",
            "desktop",
            "main",
        ]);
        assert_eq!(before.invocation().command, "dx.desktop");
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((before.invocation(), "branch")).0,
            Some("main")
        );

        let equals = Parsed::new(&["vmux", "--inspect-snapshot=/tmp/s.bin", "desktop", "main"]);
        assert_eq!(equals.invocation().command, "dx.desktop");
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((equals.invocation(), "branch")).0,
            Some("main")
        );

        let after = Parsed::new(&[
            "vmux",
            "desktop",
            "main",
            "--inspect-snapshot",
            "/tmp/s.bin",
        ]);
        assert_eq!(after.invocation().command, "dx.desktop");
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((after.invocation(), "branch")).0,
            Some("main")
        );
    }

    #[cfg(feature = "runtime")]
    #[test]
    fn post_mortem_capture_writes_archive_from_live_app_before_exit() {
        let dir = std::env::temp_dir().join(format!("vmux-cli-postmortem-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("snapshot.bin");
        let _ = std::fs::remove_file(&path);

        let mut app = App::new();
        app.world_mut().spawn((
            bevy_ecs::name::Name::new("CLI runtime"),
            vmux_inspect::RuntimeIdentity::local_cli(),
            CliPostMortem(path.clone()),
        ));
        app.world_mut().spawn(CliArguments(vec!["vmux".into()]));
        app.add_plugins((vmux_inspect::InspectProbePlugin, CliRuntimePlugin))
            .add_systems(Last, |mut exit: MessageWriter<AppExit>| {
                exit.write(AppExit::Success);
            });
        let exit = app.run();

        assert_eq!(exit, AppExit::Success);
        let bytes = std::fs::read(&path).expect("post-mortem snapshot written before exit");
        assert!(!bytes.is_empty());
        let decoded =
            vmux_inspect::PostMortemArchive::try_from(bytes.as_slice()).expect("valid archive");
        assert_eq!(decoded.0.runtime.kind, vmux_api::inspect::RuntimeKind::Cli);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_mandatory_flags_prompt_interactively_and_fail_without_prompter() {
        let dx_manifest =
            FeatureManifest::parse(include_str!("../../../../sdk/vmux_dx/src/vmux.ron"));
        let catalog = CliCatalog {
            default: "dx.help".into(),
            commands: dx_manifest.cli.unwrap().commands,
        };
        let parser = CliParser::from(&catalog);

        let non_tty = parser.parse_with_prompter(
            vec!["vmux".into(), "release".into()],
            None::<fn(&vmux_feature::cli::CliArgumentManifest) -> Result<String, String>>,
        );
        assert!(matches!(non_tty, Err(CliParseError::Clap(_))));

        let mut prompted_ids = Vec::new();
        let release_inv = parser
            .parse_with_prompter(
                vec!["vmux".into(), "release".into()],
                Some(|arg: &vmux_feature::cli::CliArgumentManifest| {
                    prompted_ids.push((arg.id.clone(), arg.values.clone()));
                    Ok("macos".to_string())
                }),
            )
            .ok()
            .expect("interactive selector populates missing --platform");
        assert_eq!(release_inv.command, "dx.release");
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((&release_inv, "platform")).0,
            Some("macos")
        );
        assert_eq!(prompted_ids.len(), 1);
        assert_eq!(prompted_ids[0].0, "platform");
        assert!(prompted_ids[0].1.contains(&"ios".to_string()));

        let new_inv = parser
            .parse_with_prompter(
                vec!["vmux".into(), "new".into()],
                Some(|arg: &vmux_feature::cli::CliArgumentManifest| {
                    assert_eq!(arg.id, "name");
                    assert!(arg.values.is_empty());
                    Ok("hello_vmux".to_string())
                }),
            )
            .ok()
            .expect("interactive text prompt populates missing NAME");
        assert_eq!(new_inv.command, "dx.new");
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((&new_inv, "name")).0,
            Some("hello_vmux")
        );
    }

    #[test]
    fn terminal_send_parses_trailing_options_and_double_dash_literals() {
        let manifest =
            FeatureManifest::parse(include_str!("../../../feature/vmux_terminal/src/vmux.ron"));
        let catalog = CliCatalog {
            default: "dx.help".into(),
            commands: manifest.cli.unwrap().commands,
        };
        let parser = CliParser::from(&catalog);

        let inv = parser
            .parse_with_prompter(
                vec![
                    "vmux".into(),
                    "terminal".into(),
                    "send".into(),
                    "echo".into(),
                    "--terminal".into(),
                    "term-1".into(),
                    "--enter".into(),
                ],
                None::<fn(&vmux_feature::cli::CliArgumentManifest) -> Result<String, String>>,
            )
            .ok()
            .expect("terminal send parses");
        assert_eq!(
            vmux_ecs::cli::CliArgValues::from((&inv, "text")).0,
            vec!["echo"]
        );
        assert_eq!(
            vmux_ecs::cli::CliArgValue::from((&inv, "terminal")).0,
            Some("term-1")
        );
        assert!(vmux_ecs::cli::CliFlag::from((&inv, "enter")).0);

        let dash_inv = parser
            .parse_with_prompter(
                vec![
                    "vmux".into(),
                    "terminal".into(),
                    "send".into(),
                    "--".into(),
                    "-l".into(),
                    "C-c".into(),
                ],
                None::<fn(&vmux_feature::cli::CliArgumentManifest) -> Result<String, String>>,
            )
            .ok()
            .expect("terminal send parses");
        assert_eq!(
            vmux_ecs::cli::CliArgValues::from((&dash_inv, "text")).0,
            vec!["-l", "C-c"]
        );
        assert!(!vmux_ecs::cli::CliFlag::from((&dash_inv, "literal")).0);
    }
}
