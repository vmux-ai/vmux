use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

#[cfg(not(feature = "runtime-cli"))]
use vmux_ecs::cli::CliOutcome;
use vmux_ecs::cli::CliWake;
use vmux_job::JobWake;

use super::inspect::WorktreeMatcher;
use super::progress_feed::{
    AnsiText, CargoLineObserver, CurrentDetail, LockHolder, LockHolderSet, ProgressFeed,
};
use super::terminal::KeyReader;
use super::*;
use crate::policy::GIB;
use crate::tooling::jobs::Acquire;
use crate::tui_render::CockpitInput;

#[test]
fn duplicate_storage_check_and_preflight_deduplicate_per_operation() {
    let mut app = App::new();
    app.world_mut().spawn((
        Name::new("DX terminal mode"),
        TerminalMode {
            interactive: false,
            color: false,
            width: 80,
            theme: ThemePreset::CatppuccinMocha,
        },
    ));
    app.insert_resource(JobWake(Arc::new(CliWake::current()).into()))
        .add_plugins((vmux_job::JobsPlugin, TuiPlugin));
    let root = app
        .world_mut()
        .spawn((
            CliInvocation {
                command: "dx.build".into(),
                arguments: Default::default(),
            },
            HudSession::from_invocation(
                &CliInvocation {
                    command: "dx.build".into(),
                    arguments: Default::default(),
                },
                false,
                false,
            ),
        ))
        .id();
    app.world_mut()
        .spawn((crate::steps::StoragePreflightStep, ChildOf(root)));
    app.world_mut().write_message(StorageReported {
        root,
        free_bytes: 400 * GIB,
        cache_bytes: None,
        warning: None,
        phase: StoragePhase::Check,
        profile: None,
    });
    app.update();
    let session = app.world().get::<HudSession>(root).unwrap();
    assert!(session.pending_check_storage.is_some());
    assert!(!session.preflight_storage_reported);
    app.world_mut().write_message(StorageReported {
        root,
        free_bytes: 399 * GIB,
        cache_bytes: None,
        warning: None,
        phase: StoragePhase::Preflight,
        profile: None,
    });
    app.update();
    let session = app.world().get::<HudSession>(root).unwrap();
    assert!(session.pending_check_storage.is_none());
    assert!(session.preflight_storage_reported);
    assert_eq!(session.free_bytes, Some(399 * GIB));
}

#[cfg(not(feature = "runtime-cli"))]
#[test]
fn non_interactive_tui_command_fails_fast_without_spawning_a_cockpit() {
    let mut app = App::new();
    app.world_mut().spawn((
        Name::new("DX terminal mode"),
        TerminalMode {
            interactive: false,
            color: false,
            width: 80,
            theme: ThemePreset::CatppuccinMocha,
        },
    ));
    app.insert_resource(JobWake(Arc::new(CliWake::current()).into()))
        .add_plugins((vmux_job::JobsPlugin, TuiPlugin));
    let root = app
        .world_mut()
        .spawn(CliInvocation {
            command: "dx.tui".into(),
            arguments: Default::default(),
        })
        .id();
    app.update();
    let result = app.world().get::<CliOutcome>(root).unwrap();
    assert!(
        result
            .0
            .as_ref()
            .unwrap_err()
            .contains("Interactive TUI requires a terminal")
    );
}

#[test]
fn lock_wait_stays_silent_when_fast_and_tracks_contention_after_threshold() {
    let mut app = App::new();
    app.world_mut().spawn((
        Name::new("DX terminal mode"),
        TerminalMode {
            interactive: true,
            color: false,
            width: 80,
            theme: ThemePreset::CatppuccinMocha,
        },
    ));
    app.insert_resource(JobWake(Arc::new(CliWake::current()).into()))
        .add_plugins((vmux_job::JobsPlugin, TuiPlugin));
    let target = PathBuf::from("/tmp/vmux-test-cargo");
    let job = app
        .world_mut()
        .spawn(Acquire {
            root: PathBuf::from("/tmp/vmux-root"),
            target: target.clone(),
        })
        .id();
    app.update();
    assert!(
        app.world()
            .iter_entities()
            .find_map(|entity| entity.get::<Hud>())
            .unwrap()
            .active_lock
            .is_none()
    );
    app.world_mut()
        .get_mut::<LockWaitTiming>(job)
        .unwrap()
        .started = Instant::now() - Duration::from_secs(1);
    app.update();
    assert_eq!(
        app.world()
            .iter_entities()
            .find_map(|entity| entity.get::<Hud>())
            .unwrap()
            .active_lock
            .as_ref()
            .map(|(entity, path, _)| (*entity, path.clone())),
        Some((job, target))
    );
    app.world_mut().entity_mut(job).despawn();
    app.update();
    assert!(
        app.world()
            .iter_entities()
            .find_map(|entity| entity.get::<Hud>())
            .unwrap()
            .active_lock
            .is_none()
    );
}

#[test]
fn compact_path_fits_long_target_paths() {
    let long = Path::new("/Users/example/.vmux/projects/github.com/vmux-ai/vmux/.vmux/cargo");
    let compact = crate::tui_render::CompactPath(long).fit(28);
    assert!(crate::tui_theme::TextMeasure(&compact).display_width() <= 28);
    assert!(compact.ends_with("cargo"));
}

#[test]
fn key_reader_decodes_arrow_vim_theme_and_action_sequences() {
    let mut reader = KeyReader::new();
    reader
        .pending
        .extend_from_slice(b"\x1b[A\x1b[B\x1b[C\x1b[Dkj\tptT\r\x02oz\x1bq\x03\x0f\x1b[111;5ufyn");
    let mut decoded = Vec::new();
    while let Some(input) = reader.take_one(true) {
        decoded.push(input);
    }
    assert_eq!(
        decoded,
        vec![
            CockpitInput::Up,
            CockpitInput::Down,
            CockpitInput::Right,
            CockpitInput::Left,
            CockpitInput::Up,
            CockpitInput::Down,
            CockpitInput::Tab,
            CockpitInput::Profile,
            CockpitInput::ThemeNext,
            CockpitInput::ThemePrev,
            CockpitInput::Enter,
            CockpitInput::Leader,
            CockpitInput::NextPane,
            CockpitInput::ZoomPane,
            CockpitInput::Escape,
            CockpitInput::Quit,
            CockpitInput::Interrupt,
            CockpitInput::ToggleExpand,
            CockpitInput::ToggleExpand,
            CockpitInput::ToggleFollow,
            CockpitInput::ConfirmYes,
            CockpitInput::ConfirmNo,
        ]
    );
    reader.pending.extend_from_slice(b"\x1b[");
    assert_eq!(reader.take_one(false), None);
    reader.pending.extend_from_slice(b"A");
    assert_eq!(reader.take_one(false), Some(CockpitInput::Up));
}

#[test]
fn mark_current_worktree_matches_longest_enclosing_root() {
    let mut items = vec![
        (
            "main".into(),
            Some("main".into()),
            PathBuf::from("/repo"),
            false,
            false,
        ),
        (
            "feat".into(),
            Some("feat".into()),
            PathBuf::from("/repo/worktrees/feat"),
            false,
            false,
        ),
    ];
    let _ = WorktreeMatcher::from((
        Path::new("/repo/worktrees/feat/crates/vmux_dx"),
        items.as_mut_slice(),
    ));
    assert!(!items[0].3);
    assert!(items[1].3);
}

#[test]
fn live_progress_extracts_cargo_and_tool_status_lines() {
    assert_eq!(
        Option::<String>::from(AnsiText(
            "   \x1b[1;32mCompiling\x1b[0m vmux_desktop v0.0.35 (/Users/example/vmux)"
        )),
        Some("Compiling vmux_desktop v0.0.35".into())
    );
    assert_eq!(
        Option::<String>::from(AnsiText("    Finished `dev` profile in 4.2s")),
        Some("Finished `dev` profile in 4.2s".into())
    );
    assert_eq!(
        Option::<String>::from(AnsiText("warning: unused variable")),
        None
    );
}

#[test]
fn live_progress_parses_cargo_json_and_preserves_plain_and_unknown_json() {
    let feed = ProgressFeed::global();
    feed.clear();
    assert_eq!(
        Option::<String>::from(CargoLineObserver(
            feed,
            r#"{"reason":"compiler-artifact","target":{"name":"vmux_ecs"},"fresh":false}"#,
        )),
        None
    );
    assert_eq!(
        CurrentDetail::from(feed).0.as_deref(),
        Some("Compiling vmux_ecs (1 built)")
    );
    assert_eq!(
        Option::<String>::from(CargoLineObserver(
            feed,
            r#"{"reason":"compiler-message","message":{"rendered":"error: expected `;`\n"}}"#,
        )),
        Some("error: expected `;`".into())
    );
    let custom_json = r#"{"reason":"failure","message":"connection refused"}"#;
    assert_eq!(
        Option::<String>::from(CargoLineObserver(feed, custom_json)),
        Some(custom_json.into())
    );
    let _ = LockHolderSet::from((feed, Some("PID 4242: cargo build".into())));
    assert_eq!(
        LockHolder::from(feed).0.as_deref(),
        Some("PID 4242: cargo build")
    );
    let _ = LockHolderSet::from((feed, None));
    feed.clear();
}
