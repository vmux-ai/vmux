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
            "../../../../../sdk/vmux_dx/src/vmux.ron"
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
        .add_systems(
            bevy_app::Update,
            |invocations: Query<Entity, (With<CliInvocation>, Without<CliOutcome>)>,
             mut commands: Commands| {
                for entity in &invocations {
                    commands.entity(entity).insert(CliOutcome(Ok(0)));
                }
            },
        );
    let exit = app.run();

    assert_eq!(exit, AppExit::Success);
    let bytes = std::fs::read(&path).expect("post-mortem snapshot written before exit");
    assert!(!bytes.is_empty());
    let decoded =
        vmux_inspect::PostMortemArchive::try_from(bytes.as_slice()).expect("valid archive");
    assert_eq!(decoded.0.runtime.kind, vmux_api::inspect::RuntimeKind::Cli);
    assert!(
        !decoded.0.snapshot.entities.is_empty(),
        "post-mortem snapshot must include captured entities from ECS schedules"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "runtime")]
#[test]
fn post_mortem_capture_defers_app_exit_until_ecs_schedules_complete() {
    let dir = std::env::temp_dir().join(format!(
        "vmux-cli-postmortem-deferred-{}",
        std::process::id()
    ));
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
        .add_systems(
            bevy_app::Update,
            |invocations: Query<Entity, (With<CliInvocation>, Without<CliOutcome>)>,
             mut commands: Commands| {
                for entity in &invocations {
                    commands.entity(entity).insert(CliOutcome(Ok(0)));
                }
            },
        );
    app.finish();
    app.cleanup();

    app.update();
    assert_eq!(
        app.should_exit(),
        None,
        "AppExit must wait until post-mortem capture completes"
    );
    assert!(!path.exists());

    app.update();
    assert_eq!(app.should_exit(), None);

    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::Success));
    let bytes = std::fs::read(&path).expect("post-mortem archive written before AppExit");
    let decoded =
        vmux_inspect::PostMortemArchive::try_from(bytes.as_slice()).expect("valid archive");
    assert_eq!(decoded.0.runtime.kind, vmux_api::inspect::RuntimeKind::Cli);
    assert!(!decoded.0.snapshot.entities.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_mandatory_flags_prompt_interactively_and_fail_without_prompter() {
    let dx_manifest =
        FeatureManifest::parse(include_str!("../../../../../sdk/vmux_dx/src/vmux.ron"));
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
    let manifest = FeatureManifest::parse(include_str!(
        "../../../../feature/vmux_terminal/src/vmux.ron"
    ));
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
