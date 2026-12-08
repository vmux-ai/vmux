use std::path::{Path, PathBuf};

use super::terminal::{KeyReader, KeyReaderMut};
use super::*;
use crate::tui_render::CockpitInput;

#[test]
fn key_reader_decodes_arrow_vim_theme_and_action_sequences() {
    let mut reader = KeyReader::new();
    reader
        .pending
        .extend_from_slice(b"\x1b[A\x1b[B\x1b[C\x1b[Dkj\tptT\r\x02oz\x1bq\x03\x0f\x1b[111;5ufyn");
    let mut decoded = Vec::new();
    while let Some(input) = KeyReaderMut(&mut reader).take_one(true) {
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
    assert_eq!(KeyReaderMut(&mut reader).take_one(false), None);
    reader.pending.extend_from_slice(b"A");
    assert_eq!(
        KeyReaderMut(&mut reader).take_one(false),
        Some(CockpitInput::Up)
    );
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
fn live_progress_parses_cargo_json_and_preserves_plain_and_unknown_json() {
    LiveProgress::clear();
    assert_eq!(
        LiveProgress::observe_line(
            r#"{"reason":"compiler-artifact","target":{"name":"vmux_ecs"},"fresh":false}"#
        ),
        None
    );
    assert_eq!(
        LiveProgress::current().as_deref(),
        Some("Compiling vmux_ecs (1 built)")
    );
    assert_eq!(
        LiveProgress::observe_line(
            r#"{"reason":"compiler-message","message":{"rendered":"error: expected `;`\n"}}"#
        ),
        Some("error: expected `;`".into())
    );
    let custom_json = r#"{"reason":"failure","message":"connection refused"}"#;
    assert_eq!(
        LiveProgress::observe_line(custom_json),
        Some(custom_json.into())
    );
    LiveProgress::set_lock_holder(Some("PID 4242: cargo build".into()));
    assert_eq!(
        LiveProgress::lock_holder().as_deref(),
        Some("PID 4242: cargo build")
    );
    LiveProgress::set_lock_holder(None);
    LiveProgress::clear();
}
