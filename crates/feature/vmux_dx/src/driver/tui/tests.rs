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
