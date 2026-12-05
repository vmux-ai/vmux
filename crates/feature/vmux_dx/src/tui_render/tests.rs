use std::path::Path;
use std::time::Duration;

use vmux_ecs::Order;

use super::*;
use crate::policy::GIB;

fn spawn_test_cockpit(
    worktrees: Vec<(&str, Option<&str>, &str, bool, bool)>,
    free_bytes: Option<u64>,
    cols: u16,
    rows: u16,
) -> (App, Entity, Entity) {
    let mut app = App::new();
    app.insert_resource(TerminalMode {
        interactive: true,
        color: false,
        width: cols,
        theme: ThemePreset::CatppuccinMocha,
    })
    .add_plugins(CockpitPlugin);
    let root = app.world_mut().spawn_empty().id();
    let current = worktrees.iter().position(|entry| entry.3).unwrap_or(0);
    let cockpit = app
        .world_mut()
        .spawn((
            Cockpit,
            ChildOf(root),
            CockpitFocus(CockpitPanel::Actions),
            CockpitSelection {
                action_index: 0,
                worktree_index: current,
            },
            CockpitProfile::Dev,
            CockpitLayout {
                zoomed: false,
                sidebar_open: true,
                leader_active: false,
            },
            CockpitFrame(0),
            CockpitStatus(None),
            CockpitStorage(free_bytes),
            CockpitViewport { cols, rows },
            RenderedFrame::default(),
        ))
        .id();
    for (idx, (display, branch, path, is_current, dirty)) in worktrees.into_iter().enumerate() {
        app.world_mut().spawn((
            Name::new(display.to_owned()),
            Order(idx as u32),
            CockpitWorktree {
                branch: branch.map(str::to_owned),
                path: PathBuf::from(path),
                current: is_current,
                dirty,
            },
            ChildOf(cockpit),
        ));
    }
    app.update();
    (app, root, cockpit)
}

#[test]
fn mascot_maps_step_names_and_recovery_hints_match_known_failures() {
    assert_eq!(
        Mascot::from_step_name("Check build storage"),
        Mascot::Storage
    );
    assert_eq!(Mascot::from_step_name("Acquire target lock"), Mascot::Lock);
    assert_eq!(Mascot::from_step_name("Build desktop app"), Mascot::Cargo);
    assert_eq!(Mascot::from_step_name("Sign debug binaries"), Mascot::Sign);
    assert_eq!(Mascot::from_step_name("Launch desktop app"), Mascot::Launch);
    assert_eq!(Mascot::from_step_name("Clean build cache"), Mascot::Clean);
    assert!(
        TerminalMode::recovery_hint("Insufficient build space: need 12 GiB free")
            .unwrap()
            .contains("vmux cache clean --apply")
    );
    assert!(
        TerminalMode::recovery_hint("Branch has no worktree; create its worktree explicitly first")
            .unwrap()
            .contains("vmux tui")
    );
    assert!(
        TerminalMode::recovery_hint(
            "No completed dev app for branch main; run vmux build main first"
        )
        .unwrap()
        .contains("--no-build")
    );
}

#[test]
fn cockpit_navigation_switches_panels_profiles_themes_and_confirms_selection() {
    let (mut app, root, cockpit) = spawn_test_cockpit(
        vec![
            ("main", Some("main"), "/repo/vmux", true, false),
            ("feat/tui", Some("feat/tui"), "/repo/vmx-293", false, true),
        ],
        Some(400 * GIB),
        120,
        32,
    );
    for key in [
        CockpitInput::Down,
        CockpitInput::Right,
        CockpitInput::ThemeNext,
        CockpitInput::FocusSpaces,
        CockpitInput::Down,
        CockpitInput::Enter,
    ] {
        app.world_mut().write_message(TerminalKey(key));
        app.update();
    }
    let decisions: Vec<CockpitDecided> = app
        .world_mut()
        .resource_mut::<Messages<CockpitDecided>>()
        .drain()
        .collect();
    assert_eq!(
        decisions,
        vec![CockpitDecided {
            root,
            action: CockpitAction::Build,
            branch: Some("feat/tui".into()),
            path: Some(PathBuf::from("/repo/vmx-293")),
            profile: CockpitProfile::Local,
            theme: ThemePreset::CatppuccinLatte,
        }]
    );
    let rendered = &app.world().get::<RenderedFrame>(cockpit).unwrap().0;
    assert!(rendered.contains("SPACES"));
    assert!(rendered.contains("Commands"));
    assert!(rendered.contains("Appearance"));
    assert!(rendered.contains("vmux://"));
    assert!(rendered.contains("vmux build feat/tui -p local"));
    assert!(rendered.contains("catppuccin-latte"));
    assert!(rendered.contains("400.0 GiB"));
}

#[test]
fn compact_cockpit_renders_focused_pane_and_wraps_long_diagnostic_tokens() {
    let (mut app, _, cockpit) = spawn_test_cockpit(
        vec![("main", Some("main"), "/repo/vmux", true, false)],
        None,
        80,
        24,
    );
    app.world_mut()
        .write_message(TerminalKey(CockpitInput::FocusThemes));
    app.update();
    assert!(
        app.world()
            .get::<RenderedFrame>(cockpit)
            .unwrap()
            .0
            .contains("Appearance")
    );
    app.world_mut()
        .get_mut::<CockpitViewport>(cockpit)
        .unwrap()
        .cols = 60;
    app.world_mut()
        .write_message(TerminalKey(CockpitInput::FocusSpaces));
    app.update();
    assert!(
        app.world()
            .get::<RenderedFrame>(cockpit)
            .unwrap()
            .0
            .contains("Spaces")
    );
    let long_path = "/very/long/workspace/path/that/exceeds/card/width/final_filename.rs";
    let wrapped = TerminalMode::wrap_text(long_path, 20);
    assert!(wrapped.len() > 1);
    assert_eq!(wrapped.concat(), long_path);
}

#[test]
fn desktop_ctrl_b_chords_focus_panes_zoom_and_switch_profiles() {
    let (mut app, _, cockpit) = spawn_test_cockpit(
        vec![("main", Some("main"), "/repo/vmux", true, false)],
        None,
        120,
        32,
    );
    assert_eq!(
        app.world().get::<CockpitFocus>(cockpit).unwrap().0,
        CockpitPanel::Actions
    );
    for key in [CockpitInput::Leader, CockpitInput::Left] {
        app.world_mut().write_message(TerminalKey(key));
        app.update();
    }
    assert_eq!(
        app.world().get::<CockpitFocus>(cockpit).unwrap().0,
        CockpitPanel::Spaces
    );
    for key in [
        CockpitInput::Leader,
        CockpitInput::ToggleSidebar,
        CockpitInput::Leader,
        CockpitInput::ZoomPane,
    ] {
        app.world_mut().write_message(TerminalKey(key));
        app.update();
    }
    let layout = app.world().get::<CockpitLayout>(cockpit).unwrap();
    assert!(!layout.sidebar_open);
    assert!(layout.zoomed);
    assert_eq!(
        app.world().get::<CockpitFocus>(cockpit).unwrap().0,
        CockpitPanel::Actions
    );
    let zoomed_view = &app.world().get::<RenderedFrame>(cockpit).unwrap().0;
    assert!(zoomed_view.contains("zoom"));
    assert!(zoomed_view.contains("Commands"));
    assert!(!zoomed_view.contains("SPACES"));
    for key in [
        CockpitInput::Leader,
        CockpitInput::ConfirmNo,
        CockpitInput::Leader,
        CockpitInput::Escape,
    ] {
        app.world_mut().write_message(TerminalKey(key));
        app.update();
    }
    assert_eq!(
        *app.world().get::<CockpitProfile>(cockpit).unwrap(),
        CockpitProfile::Local
    );
    assert!(
        !app.world()
            .get::<CockpitLayout>(cockpit)
            .unwrap()
            .leader_active
    );
}

#[test]
fn desktop_themes_round_trip_and_render_cards_cleanly_without_color() {
    for preset in ThemePreset::ALL {
        assert_eq!(ThemePreset::parse(preset.id()), Some(preset));
    }
    let mode = TerminalMode {
        interactive: true,
        color: false,
        width: 72,
        theme: ThemePreset::TokyoNight,
    };
    let summary = mode.summary_card(
        "desktop",
        (Some("feat/tui"), Some("150435e")),
        Some("dev"),
        Some(Path::new("/tmp/target/debug/Vmux Dev.app")),
        Some(250 * GIB),
        Duration::from_millis(2400),
    );
    assert!(!summary.contains('\x1b'));
    assert!(summary.contains("feat/tui (150435e)"));
    assert!(summary.contains("250.0 GiB free"));
    assert!(summary.contains("2.4s"));
    let error = mode.error_card(
        "Insufficient build space",
        TerminalMode::recovery_hint("Insufficient build space"),
    );
    assert!(!error.contains('\x1b'));
    assert!(error.contains("try"));
    assert!(error.contains("vmux cache clean --apply"));
}

#[test]
fn builder_tui_renders_wide_and_narrow_views_with_lock_and_diagnostics() {
    let mode = TerminalMode {
        interactive: true,
        color: false,
        width: 110,
        theme: ThemePreset::TokyoNight,
    };
    let steps = vec![
        (
            "Check build storage".to_string(),
            builder::BuilderStepState::Done,
            Some(Duration::from_millis(300)),
        ),
        (
            "Build desktop app".to_string(),
            builder::BuilderStepState::Running,
            Some(Duration::from_secs(12)),
        ),
    ];
    let feed = builder_feed::BuildFeedSnapshot {
        compiled_crates: 42,
        current_crate: Some("vmux_desktop".into()),
        recent_crates: vec!["vmux_ecs".into(), "vmux_desktop".into()],
        lock_holder: Some("PID 83765: cargo build -p vmux_cli".into()),
        diagnostics: vec![
            builder_feed::BuildDiagnostic {
                level: builder_feed::DiagnosticLevel::Error,
                crate_name: "vmux_dx".into(),
                location: Some("src/lib.rs:10".into()),
                message: "type mismatch".into(),
                rendered: "error[E0308]: type mismatch".into(),
            },
            builder_feed::BuildDiagnostic {
                level: builder_feed::DiagnosticLevel::Warning,
                crate_name: "vmux_dx".into(),
                location: None,
                message: "unused var".into(),
                rendered: "warning: unused var".into(),
            },
        ],
        error_count: 1,
        warning_count: 1,
        logs: vec!["Compiling vmux_desktop v0.0.35".into()],
        revision: 3,
    };

    let mut view = builder::BuilderView::default();
    let overview = builder::render_frame(
        mode,
        110,
        26,
        2,
        &view,
        "build",
        Some("vmx-363"),
        Some("local"),
        Some("57124d7"),
        Duration::from_secs(15),
        Some(240 * GIB),
        Some(("…/vmx-363/target", Duration::from_secs(4))),
        &steps,
        &feed,
    );
    assert!(overview.contains("LOCK HELD"));
    assert!(overview.contains("PID 83765"));
    assert!(overview.contains("42 crates"));
    assert!(overview.contains("Build desktop app"));

    view.tab = builder::BuilderTab::Diagnostics;
    view.errors_only = true;
    let diags = builder::render_frame(
        mode,
        110,
        26,
        3,
        &view,
        "build",
        Some("vmx-363"),
        Some("local"),
        None,
        Duration::from_secs(16),
        None,
        None,
        &steps,
        &feed,
    );
    assert!(diags.contains("type mismatch"));
    assert!(!diags.contains("unused var"));

    view.tab = builder::BuilderTab::Logs;
    let narrow = builder::render_frame(
        mode,
        72,
        24,
        4,
        &view,
        "build",
        Some("vmx-363"),
        Some("local"),
        None,
        Duration::from_secs(17),
        None,
        None,
        &steps,
        &feed,
    );
    assert!(narrow.contains("FOLLOW"));
    assert!(narrow.contains("Compiling vmux_desktop"));
}
