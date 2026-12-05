use std::path::{Path, PathBuf};

use super::terminal::KeyReader;
use super::*;
use crate::tui_render::CockpitInput;

#[test]
fn key_reader_decodes_arrow_vim_theme_and_action_sequences() {
    let mut reader = KeyReader::new();
    reader
        .pending
        .extend_from_slice(b"\x1b[A\x1b[B\x1b[C\x1b[Dkj\tptT\r\x02oz\x1bq\x03yn");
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
            CockpitInput::Quit,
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
    InspectCockpit::mark_current_worktree(
        &mut items,
        Path::new("/repo/worktrees/feat/crates/vmux_dx"),
    );
    assert!(!items[0].3);
    assert!(items[1].3);
}

#[test]
fn live_progress_extracts_cargo_and_tool_status_lines() {
    assert_eq!(
        progress::LiveProgress::extract_status(
            "   \x1b[1;32mCompiling\x1b[0m vmux_desktop v0.0.35 (/Users/example/vmux)"
        ),
        Some("Compiling vmux_desktop v0.0.35".into())
    );
    assert_eq!(
        progress::LiveProgress::extract_status("    Finished `dev` profile in 4.2s"),
        Some("Finished `dev` profile in 4.2s".into())
    );
    assert_eq!(
        progress::LiveProgress::extract_status("warning: unused variable"),
        None
    );
}

#[test]
fn live_progress_parses_cargo_json_artifacts_diagnostics_and_lock_holder() {
    LiveProgress::reset_feed();
    LiveProgress::set_lock_holder(Some("PID 4242: cargo build -p vmux_cli".into()));
    LiveProgress::observe_line(
        r#"{"reason":"compiler-artifact","target":{"name":"vmux_ecs"},"fresh":false}"#,
    );
    LiveProgress::observe_line(
        r#"{"reason":"compiler-message","target":{"name":"vmux_dx"},"message":{"level":"error","message":"expected `;`","rendered":"error: expected `;`\n --> src/lib.rs:12:5","spans":[{"file_name":"src/lib.rs","line_start":12,"is_primary":true}]}}"#,
    );
    LiveProgress::observe_line(
        r#"{"reason":"compiler-message","target":{"name":"vmux_dx"},"message":{"level":"warning","message":"unused import","rendered":"warning: unused import","spans":[]}}"#,
    );

    let snap = LiveProgress::snapshot();
    assert_eq!(snap.compiled_crates, 1);
    assert_eq!(snap.current_crate.as_deref(), Some("vmux_ecs"));
    assert_eq!(
        snap.lock_holder.as_deref(),
        Some("PID 4242: cargo build -p vmux_cli")
    );
    assert_eq!(snap.error_count, 1);
    assert_eq!(snap.warning_count, 1);
    assert_eq!(
        snap.diagnostics[0].level,
        crate::tui_render::builder_feed::DiagnosticLevel::Error
    );
    assert_eq!(
        snap.diagnostics[0].location.as_deref(),
        Some("src/lib.rs:12")
    );

    let mut reader = KeyReader::new();
    reader.pending.extend_from_slice(b"ef");
    assert_eq!(reader.take_one(true), Some(CockpitInput::FilterErrors));
    assert_eq!(reader.take_one(true), Some(CockpitInput::ToggleFollow));
    LiveProgress::reset_feed();
}
