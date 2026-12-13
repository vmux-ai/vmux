use bevy_input::keyboard::Key;
use bevy_input::keyboard::KeyCode;
use vmux_api::input::{KeyModifiers, KeyStroke};
use vmux_api::protocol::{CopyModeKey as K, ProcessId};
use vmux_layout::settings::{
    FocusRingSettings, LayoutSettings, PaneSettings, SideSheetSettings, WindowSettings,
};
use vmux_setting::{AppSettings, BrowserSettings, ShortcutSettings};

use super::input::CopyModeKeyInput;
use super::{CopyModeBinding, CopyModeKeyMapper, TerminalInput};
use crate::host::state::{TerminalCopyMode, TerminalMode};

pub(super) fn process_id(byte: u8) -> ProcessId {
    ProcessId([byte; 16])
}

pub(super) fn test_settings() -> AppSettings {
    AppSettings {
        browser: BrowserSettings {
            startup_url: "about:blank".to_string(),
            ..Default::default()
        },
        layout: LayoutSettings {
            radius: 0.0,
            window: WindowSettings { padding: 0.0 },
            pane: PaneSettings::default(),
            side_sheet: SideSheetSettings::default(),
            focus_ring: FocusRingSettings::default(),
        },
        shortcuts: ShortcutSettings::default(),
        terminal: None,
        auto_update: false,
        update_channel: Default::default(),
        agent: vmux_setting::AgentSettings::default(),
        spaces: Default::default(),
        projects: Default::default(),
        recording: Default::default(),
        editor: Default::default(),
        appearance: Default::default(),
    }
}

#[test]
fn bracketed_paste_wraps_payload() {
    assert_eq!(
        TerminalInput::bracketed(b"hi"),
        b"\x1b[200~hi\x1b[201~".to_vec()
    );
}

#[test]
fn web_terminal_key_events_delegate_text_to_pty_bytes() {
    let event = KeyStroke {
        key: "a".to_string(),
        code: "KeyA".to_string(),
        text: Some("a".to_string()),
        ..Default::default()
    };

    assert_eq!(TerminalInput::bytes(&event), b"a".to_vec());
}

#[test]
fn web_terminal_key_events_delegate_control_sequences() {
    let event = KeyStroke {
        key: "c".to_string(),
        code: "KeyC".to_string(),
        mods: KeyModifiers {
            ctrl: true,
            ..Default::default()
        },
        ..Default::default()
    };

    assert_eq!(TerminalInput::bytes(&event), vec![3]);
}

#[test]
fn web_terminal_key_events_ignore_modifier_keys() {
    let event = KeyStroke {
        key: "Shift".to_string(),
        code: "ShiftLeft".to_string(),
        mods: KeyModifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    };

    assert!(TerminalInput::bytes(&event).is_empty());
}

#[test]
fn vim_visual_keys_map_to_copy_mode_actions() {
    assert_eq!(
        CopyModeBinding::map_key(&Key::Character("v".into()), false),
        Some(K::StartSelection)
    );
    assert_eq!(
        CopyModeBinding::map_key(&Key::Character("V".into()), false),
        Some(K::StartLineSelection)
    );
    assert_eq!(
        CopyModeBinding::map_key(&Key::Character("e".into()), true),
        Some(K::Down)
    );
    assert_eq!(
        CopyModeBinding::map_key(&Key::Character("y".into()), true),
        Some(K::Up)
    );
    assert_eq!(
        CopyModeBinding::map_key(&Key::Character("y".into()), false),
        Some(K::Copy)
    );
    assert_eq!(
        CopyModeBinding::map_key(&Key::Character("c".into()), true),
        Some(K::Exit)
    );
}

#[test]
fn vim_g_ends_visual_selection_at_last_non_blank() {
    let mut copy_mode = TerminalCopyMode::default();

    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_key_with_state(&Key::Character("g".into()), false),
        None
    );
    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_key_with_state(&Key::Character("_".into()), false),
        Some(K::LastNonBlank)
    );
}

#[test]
fn vim_visual_motion_keys_map_to_copy_mode_actions() {
    let mut copy_mode = TerminalCopyMode::default();

    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_keys(CopyModeKeyInput::new(
            &Key::Character("w".into()),
            KeyCode::KeyW
        )),
        vec![K::WordForward]
    );
    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_keys(CopyModeKeyInput::shift(
            &Key::Character("W".into()),
            KeyCode::KeyW
        )),
        vec![K::BigWordForward]
    );
    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_keys(CopyModeKeyInput::new(
            &Key::Character("b".into()),
            KeyCode::KeyB
        )),
        vec![K::WordBackward]
    );
    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_keys(CopyModeKeyInput::new(
            &Key::Character("e".into()),
            KeyCode::KeyE
        )),
        vec![K::WordEndForward]
    );

    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_keys(CopyModeKeyInput::new(
            &Key::Character("g".into()),
            KeyCode::KeyG
        )),
        Vec::<K>::new()
    );
    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_keys(CopyModeKeyInput::new(
            &Key::Character("e".into()),
            KeyCode::KeyE
        )),
        vec![K::WordEndBackward]
    );

    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_keys(CopyModeKeyInput::new(
            &Key::Character("3".into()),
            KeyCode::Digit3
        )),
        Vec::<K>::new()
    );
    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_keys(CopyModeKeyInput::new(
            &Key::Character("w".into()),
            KeyCode::KeyW
        )),
        vec![K::WordForward, K::WordForward, K::WordForward]
    );
}

#[test]
fn shifted_minus_resolves_g_() {
    let mut copy_mode = TerminalCopyMode::default();

    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_keys(CopyModeKeyInput::new(
            &Key::Character("g".into()),
            KeyCode::KeyG
        )),
        Vec::<K>::new()
    );
    assert_eq!(
        CopyModeKeyMapper(&mut copy_mode).map_keys(CopyModeKeyInput::shift(
            &Key::Character("-".into()),
            KeyCode::Minus
        )),
        vec![K::LastNonBlank]
    );
}

#[test]
fn local_copy_mode_is_active_before_service_broadcast() {
    let mode = TerminalMode::default();
    let mut copy_mode = TerminalCopyMode::default();

    assert!(!CopyModeKeyMapper(&mut copy_mode).is_active_with(&mode));

    crate::host::state::CopyModeState(&mut copy_mode).set(true);

    assert!(CopyModeKeyMapper(&mut copy_mode).is_active_with(&mode));
}

#[test]
fn service_copy_mode_broadcast_reconciles_local_latch() {
    let mode = TerminalMode::default();
    let mut copy_mode = TerminalCopyMode::default();

    crate::host::state::CopyModeState(&mut copy_mode).set(true);
    crate::host::state::CopyModeState(&mut copy_mode).set(false);

    assert!(!CopyModeKeyMapper(&mut copy_mode).is_active_with(&mode));
}

#[test]
fn exiting_copy_mode_clears_local_latch() {
    let mut copy_mode = TerminalCopyMode::default();
    crate::host::state::CopyModeState(&mut copy_mode).set(true);

    if CopyModeKeyMapper::key_exits(K::Exit) {
        crate::host::state::CopyModeState(&mut copy_mode).set(false);
    }

    assert!(!copy_mode.active);
}
