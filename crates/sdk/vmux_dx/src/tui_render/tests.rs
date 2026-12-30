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
    app.world_mut().spawn((
        Name::new("DX terminal mode"),
        TerminalMode {
            interactive: true,
            color: false,
            width: cols,
            theme: ThemePreset::CatppuccinMocha,
        },
    ));
    app.add_plugins(CockpitPlugin);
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
        super::ErrorHint("Insufficient build space: need 12 GiB free")
            .suggest()
            .unwrap()
            .contains("vmux cache clean --apply")
    );
    assert!(
        super::ErrorHint("Branch has no worktree; create its worktree explicitly first")
            .suggest()
            .unwrap()
            .contains("vmux tui")
    );
    assert!(
        super::ErrorHint("No completed dev app for branch main; run vmux build main first")
            .suggest()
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
    let wrapped = Vec::<String>::from(super::TextWrap(long_path, 20));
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
        assert_eq!(preset.as_ref().parse::<ThemePreset>().ok(), Some(preset));
    }
    let mode = TerminalMode {
        interactive: true,
        color: false,
        width: 72,
        theme: ThemePreset::TokyoNight,
    };
    let summary = super::SummaryRenderer(mode).summary_card(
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
    let error = super::PromptRenderer(mode).error_card(
        "Insufficient build space",
        super::ErrorHint("Insufficient build space").suggest(),
    );
    assert!(!error.contains('\x1b'));
    assert!(error.contains("try"));
    assert!(error.contains("vmux cache clean --apply"));
}

#[test]
fn inline_live_box_renders_compact_progress_bar_and_expand_hint() {
    let mode = TerminalMode {
        interactive: true,
        color: false,
        width: 84,
        theme: ThemePreset::TokyoNight,
    };
    let steps = vec![
        (
            "Check build storage".to_string(),
            progress::LiveStepState::Done,
            Some(Duration::from_millis(200)),
            None,
        ),
        (
            "Build desktop app".to_string(),
            progress::LiveStepState::Running,
            Some(Duration::from_secs(12)),
            Some("Compiling vmux_desktop (42 built)".to_string()),
        ),
        (
            "Sign desktop app".to_string(),
            progress::LiveStepState::Pending,
            None,
            None,
        ),
    ];
    let logs = vec![
        "Compiled vmux_ecs".to_string(),
        "Compiled vmux_desktop".to_string(),
    ];
    let rendered = String::from(&progress::LiveBoxRenderer {
        mode,
        frame: 2,
        command: "build",
        branch: Some("vmx-363"),
        profile: Some("local"),
        free_bytes: Some(231 * GIB),
        session_elapsed: Duration::from_secs(14),
        completed: 1,
        total: 3,
        compiled_crates: 42,
        active_banner: None,
        steps: &steps,
        recent_logs: &logs,
    });
    let lines: Vec<&str> = rendered.lines().collect();
    assert_eq!(lines.len(), 5);
    assert!(lines.first().unwrap().starts_with('╭'));
    assert!(lines.last().unwrap().starts_with('╰'));
    assert!(rendered.contains("vmux build"));
    assert!(rendered.contains("Ctrl+O expand"));
    assert!(rendered.contains("Branch:"));
    assert!(rendered.contains("vmx-363"));
    assert!(rendered.contains('█'));
    assert!(rendered.contains('░'));
    assert!(rendered.contains("60% 1/3 · 42 crates"));
    assert!(rendered.contains("Build desktop app"));
    assert!(rendered.contains("Compiled vmux_desktop"));
}

#[test]
fn expanded_live_box_renders_desktop_layout_and_narrow_fallback() {
    let mode = TerminalMode {
        interactive: true,
        color: false,
        width: 112,
        theme: ThemePreset::TokyoNight,
    };
    let steps = vec![
        (
            "Check build storage".to_string(),
            progress::LiveStepState::Done,
            Some(Duration::from_millis(200)),
            None,
        ),
        (
            "Build desktop app".to_string(),
            progress::LiveStepState::Running,
            Some(Duration::from_secs(12)),
            Some("Compiling vmux_desktop".to_string()),
        ),
        (
            "Sign desktop app".to_string(),
            progress::LiveStepState::Pending,
            None,
            None,
        ),
    ];
    let logs = vec![
        "Compiled vmux_ecs".to_string(),
        "warning: unused item".to_string(),
        "Compiled vmux_desktop".to_string(),
    ];
    let wide = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 112,
        rows: 24,
        frame: 2,
        command: "build",
        branch: Some("vmx-363"),
        profile: Some("local"),
        free_bytes: Some(55 * GIB),
        session_elapsed: Duration::from_secs(14),
        completed: 1,
        total: 3,
        compiled_crates: 42,
        active_banner: None,
        steps: &steps,
        logs: &logs,
        log_state: (0, true),
        layout_state: (true, false, true, 0, false),
    });
    assert!(wide.contains("PIPELINE"));
    assert!(wide.contains("01"));
    assert!(wide.contains("02"));
    assert!(wide.contains("03"));
    assert!(wide.contains('│'));
    assert!(wide.contains("vmux://build/vmx-363"));
    assert!(wide.contains("Check build storage"));
    assert!(wide.contains("Build desktop app"));
    assert!(wide.contains("Sign desktop app"));
    assert!(wide.contains("FOLLOW"));
    assert!(wide.contains("Compiled vmux_desktop"));
    assert!(wide.lines().last().unwrap().contains("^O close"));
    assert!(wide.lines().last().unwrap().contains("s/z/Tab"));
    assert!(
        wide.lines()
            .last()
            .unwrap()
            .contains("vmux://build/vmx-363")
    );
    assert_eq!(wide.lines().count(), 24);

    let embedded_page = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 112,
        rows: 24,
        frame: 2,
        command: "workflow",
        branch: Some("ci"),
        profile: None,
        free_bytes: None,
        session_elapsed: Duration::from_secs(10),
        completed: 1,
        total: 3,
        compiled_crates: 0,
        active_banner: None,
        steps: &steps,
        logs: &logs,
        log_state: (0, true),
        layout_state: (false, false, true, 0, true),
    });
    assert!(!embedded_page.contains("PIPELINE"));
    assert!(embedded_page.contains("Pipeline"));
    assert!(!embedded_page.lines().last().unwrap().contains("vmux://"));
    assert_eq!(embedded_page.lines().count(), 24);

    let zoomed_logs = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 112,
        rows: 24,
        frame: 2,
        command: "workflow",
        branch: Some("ci"),
        profile: None,
        free_bytes: None,
        session_elapsed: Duration::from_secs(10),
        completed: 0,
        total: 0,
        compiled_crates: 0,
        active_banner: Some((
            "Updating development CLI",
            Some("Compiling vmux_cli"),
            Duration::from_secs(10),
        )),
        steps: &[],
        logs: &logs,
        log_state: (0, true),
        layout_state: (true, true, true, 0, false),
    });
    assert!(!zoomed_logs.contains("PIPELINE"));
    assert!(zoomed_logs.contains("ZOOM"));
    assert!(zoomed_logs.contains("Compiled vmux_desktop"));

    let narrow = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 68,
        rows: 20,
        frame: 2,
        command: "build",
        branch: Some("vmx-363"),
        profile: Some("local"),
        free_bytes: None,
        session_elapsed: Duration::from_secs(14),
        completed: 1,
        total: 3,
        compiled_crates: 42,
        active_banner: Some((
            "Waiting for target lock",
            Some("PID 4242: cargo"),
            Duration::from_secs(3),
        )),
        steps: &steps,
        logs: &logs,
        log_state: (0, false),
        layout_state: (true, false, true, 0, false),
    });
    assert!(narrow.contains("Pipeline"));
    assert!(narrow.contains("PAUSED"));
    assert!(narrow.contains("PID 4242: cargo"));
    assert_eq!(narrow.lines().count(), 20);

    let bootstrap_wide = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 120,
        rows: 24,
        frame: 2,
        command: "run",
        branch: Some("qa-main"),
        profile: Some("dev"),
        free_bytes: None,
        session_elapsed: Duration::from_secs(45),
        completed: 0,
        total: 0,
        compiled_crates: 6,
        active_banner: Some((
            "Updating development CLI",
            Some("Compiling vmux_cli v0.0.35"),
            Duration::from_secs(45),
        )),
        steps: &[],
        logs: &logs,
        log_state: (0, true),
        layout_state: (true, false, true, 0, false),
    });
    assert!(bootstrap_wide.contains("0/1"));
    assert!(bootstrap_wide.contains("6 crates"));
    assert!(bootstrap_wide.contains('%'));
    assert!(!bootstrap_wide.contains("Preparing..."));
}

fn bar_glyphs(line: &str) -> String {
    line.chars().filter(|ch| matches!(*ch, '█' | '░')).collect()
}

#[test]
fn inline_and_expanded_live_views_match_during_bootstrap_banner() {
    let mode = TerminalMode {
        interactive: true,
        color: false,
        width: 108,
        theme: ThemePreset::TokyoNight,
    };
    let banner = Some((
        "Updating development CLI",
        Some("Compiling vmux_dx v0.0.35"),
        Duration::from_secs(29),
    ));
    let logs = vec!["Compiling vmux_dx v0.0.35".to_string()];

    let inline_f0 = String::from(&progress::LiveBoxRenderer {
        mode,
        frame: 0,
        command: "run",
        branch: Some("main"),
        profile: Some("dev"),
        free_bytes: Some(190 * GIB),
        session_elapsed: Duration::from_secs(29),
        completed: 0,
        total: 0,
        compiled_crates: 1,
        active_banner: banner,
        steps: &[],
        recent_logs: &logs,
    });
    let inline_f7 = String::from(&progress::LiveBoxRenderer {
        mode,
        frame: 7,
        command: "run",
        branch: Some("main"),
        profile: Some("dev"),
        free_bytes: Some(190 * GIB),
        session_elapsed: Duration::from_secs(29),
        completed: 0,
        total: 0,
        compiled_crates: 1,
        active_banner: banner,
        steps: &[],
        recent_logs: &logs,
    });

    let expanded_f0 = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 120,
        rows: 24,
        frame: 0,
        command: "run",
        branch: Some("main"),
        profile: Some("dev"),
        free_bytes: Some(190 * GIB),
        session_elapsed: Duration::from_secs(29),
        completed: 0,
        total: 0,
        compiled_crates: 1,
        active_banner: banner,
        steps: &[],
        logs: &logs,
        log_state: (0, true),
        layout_state: (true, false, true, 0, false),
    });
    let expanded_f7 = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 120,
        rows: 24,
        frame: 7,
        command: "run",
        branch: Some("main"),
        profile: Some("dev"),
        free_bytes: Some(190 * GIB),
        session_elapsed: Duration::from_secs(29),
        completed: 0,
        total: 0,
        compiled_crates: 1,
        active_banner: banner,
        steps: &[],
        logs: &logs,
        log_state: (0, true),
        layout_state: (true, false, true, 0, false),
    });
    let expanded_page = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 72,
        rows: 20,
        frame: 0,
        command: "run",
        branch: Some("main"),
        profile: Some("dev"),
        free_bytes: Some(190 * GIB),
        session_elapsed: Duration::from_secs(29),
        completed: 0,
        total: 0,
        compiled_crates: 1,
        active_banner: banner,
        steps: &[],
        logs: &logs,
        log_state: (0, true),
        layout_state: (false, false, true, 0, true),
    });

    assert!(inline_f0.contains("18% 0/1 · 1 crates"));
    assert!(inline_f0.contains("Updating development CLI"));
    assert!(inline_f0.contains("Compiling vmux_dx v0.0.35"));
    assert!(expanded_f0.contains("18% · 0/1 · 1 crates · 29s"));
    assert!(expanded_f0.contains("Updating development CLI"));
    assert!(expanded_f0.contains("Compiling vmux_dx v0.0.35"));
    assert!(
        expanded_f0
            .lines()
            .last()
            .unwrap()
            .contains("18% 0/1 · 29s")
    );
    assert!(
        expanded_page
            .lines()
            .next()
            .unwrap()
            .contains("18% 0/1 · 1 crates")
    );

    let inline_bar_0 = bar_glyphs(inline_f0.lines().nth(1).unwrap());
    let inline_bar_7 = bar_glyphs(inline_f7.lines().nth(1).unwrap());
    assert!(inline_bar_0.contains('█') && inline_bar_0.contains('░'));
    assert_eq!(inline_bar_0, inline_bar_7);

    let sidebar_bar_0 = bar_glyphs(
        expanded_f0
            .lines()
            .find(|line| line.contains('█') && line.contains('░'))
            .unwrap(),
    );
    let sidebar_bar_7 = bar_glyphs(
        expanded_f7
            .lines()
            .find(|line| line.contains('█') && line.contains('░'))
            .unwrap(),
    );
    assert_eq!(sidebar_bar_0, sidebar_bar_7);
}

#[test]
fn inline_and_expanded_live_views_match_for_multistep_pipeline() {
    let mode = TerminalMode {
        interactive: true,
        color: false,
        width: 104,
        theme: ThemePreset::TokyoNight,
    };
    let steps = vec![
        (
            "Check build storage".to_string(),
            progress::LiveStepState::Done,
            Some(Duration::from_millis(200)),
            None,
        ),
        (
            "Build desktop app".to_string(),
            progress::LiveStepState::Running,
            Some(Duration::from_secs(12)),
            Some("Compiling vmux_desktop v0.0.35".to_string()),
        ),
        (
            "Sign desktop app".to_string(),
            progress::LiveStepState::Pending,
            None,
            None,
        ),
        (
            "Launch desktop app".to_string(),
            progress::LiveStepState::Pending,
            None,
            None,
        ),
    ];
    let logs = vec!["Compiling vmux_desktop v0.0.35".to_string()];

    let inline = String::from(&progress::LiveBoxRenderer {
        mode,
        frame: 1,
        command: "desktop",
        branch: Some("feat/parity"),
        profile: Some("dev"),
        free_bytes: Some(210 * GIB),
        session_elapsed: Duration::from_secs(15),
        completed: 1,
        total: 4,
        compiled_crates: 4,
        active_banner: None,
        steps: &steps,
        recent_logs: &logs,
    });
    let expanded = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 120,
        rows: 24,
        frame: 1,
        command: "desktop",
        branch: Some("feat/parity"),
        profile: Some("dev"),
        free_bytes: Some(210 * GIB),
        session_elapsed: Duration::from_secs(15),
        completed: 1,
        total: 4,
        compiled_crates: 4,
        active_banner: None,
        steps: &steps,
        logs: &logs,
        log_state: (0, true),
        layout_state: (true, false, true, 0, false),
    });
    let expanded_page = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 72,
        rows: 20,
        frame: 1,
        command: "desktop",
        branch: Some("feat/parity"),
        profile: Some("dev"),
        free_bytes: Some(210 * GIB),
        session_elapsed: Duration::from_secs(15),
        completed: 1,
        total: 4,
        compiled_crates: 4,
        active_banner: None,
        steps: &steps,
        logs: &logs,
        log_state: (0, true),
        layout_state: (false, false, true, 0, true),
    });

    assert!(inline.contains("36% 1/4 · 4 crates"));
    assert!(inline.contains("Build desktop app"));
    assert!(inline.contains("Compiling vmux_desktop v0.0.35"));
    assert!(expanded.contains("36% · 1/4 · 4 crates · 15s"));
    assert!(expanded.lines().last().unwrap().contains("36% 1/4 · 15s"));
    assert!(
        expanded_page
            .lines()
            .next()
            .unwrap()
            .contains("36% 1/4 · 4 crates")
    );
}

#[test]
fn inline_and_expanded_live_views_match_in_empty_preparing_state() {
    let mode = TerminalMode {
        interactive: true,
        color: false,
        width: 96,
        theme: ThemePreset::TokyoNight,
    };
    let inline_f0 = String::from(&progress::LiveBoxRenderer {
        mode,
        frame: 0,
        command: "build",
        branch: Some("main"),
        profile: Some("dev"),
        free_bytes: None,
        session_elapsed: Duration::from_secs(3),
        completed: 0,
        total: 0,
        compiled_crates: 0,
        active_banner: None,
        steps: &[],
        recent_logs: &[],
    });
    let inline_f7 = String::from(&progress::LiveBoxRenderer {
        mode,
        frame: 7,
        command: "build",
        branch: Some("main"),
        profile: Some("dev"),
        free_bytes: None,
        session_elapsed: Duration::from_secs(3),
        completed: 0,
        total: 0,
        compiled_crates: 0,
        active_banner: None,
        steps: &[],
        recent_logs: &[],
    });
    let expanded_f0 = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 120,
        rows: 24,
        frame: 0,
        command: "build",
        branch: Some("main"),
        profile: Some("dev"),
        free_bytes: None,
        session_elapsed: Duration::from_secs(3),
        completed: 0,
        total: 0,
        compiled_crates: 0,
        active_banner: None,
        steps: &[],
        logs: &[],
        log_state: (0, true),
        layout_state: (true, false, true, 0, false),
    });
    let expanded_f7 = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 120,
        rows: 24,
        frame: 7,
        command: "build",
        branch: Some("main"),
        profile: Some("dev"),
        free_bytes: None,
        session_elapsed: Duration::from_secs(3),
        completed: 0,
        total: 0,
        compiled_crates: 0,
        active_banner: None,
        steps: &[],
        logs: &[],
        log_state: (0, true),
        layout_state: (true, false, true, 0, false),
    });
    let expanded_page = String::from(&live_expanded::ExpandedLiveView {
        mode,
        cols: 72,
        rows: 20,
        frame: 0,
        command: "build",
        branch: Some("main"),
        profile: Some("dev"),
        free_bytes: None,
        session_elapsed: Duration::from_secs(3),
        completed: 0,
        total: 0,
        compiled_crates: 0,
        active_banner: None,
        steps: &[],
        logs: &[],
        log_state: (0, true),
        layout_state: (false, false, true, 0, true),
    });

    assert!(inline_f0.contains("Preparing..."));
    assert!(!inline_f0.contains('%'));
    assert!(!inline_f0.contains("0/0"));
    assert!(expanded_f0.contains("Preparing... · 3s"));
    assert!(!expanded_f0.contains('%'));
    assert!(!expanded_f0.contains("0/0"));
    assert!(!expanded_f0.lines().last().unwrap().contains('%'));
    assert!(
        expanded_page
            .lines()
            .next()
            .unwrap()
            .contains("Preparing...")
    );
    assert!(!expanded_page.lines().next().unwrap().contains('%'));

    let inline_bar_0 = bar_glyphs(inline_f0.lines().nth(1).unwrap());
    let inline_bar_7 = bar_glyphs(inline_f7.lines().nth(1).unwrap());
    assert_ne!(inline_bar_0, inline_bar_7);

    let sidebar_bar_0 = bar_glyphs(
        expanded_f0
            .lines()
            .find(|line| line.contains('█') && line.contains('░'))
            .unwrap(),
    );
    let sidebar_bar_7 = bar_glyphs(
        expanded_f7
            .lines()
            .find(|line| line.contains('█') && line.contains('░'))
            .unwrap(),
    );
    assert_ne!(sidebar_bar_0, sidebar_bar_7);
}
