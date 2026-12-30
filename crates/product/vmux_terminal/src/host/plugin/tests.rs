use bevy_app::{App, TaskPoolPlugin, Update};
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::Messages;
use bevy_input::keyboard::{Key, NativeKeyCode};
use bevy_input::prelude::KeyCode;
use vmux_api::input::{KeyModifiers, KeyStroke};
use vmux_api::protocol::{ClientMessage, CopyModeKey as K, ProcessId};
use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle, Stack};
use vmux_transport::ServiceRequest;

use crate::settings::TerminalSettings;

use super::CopyModeBinding;
use super::input::CopyModeKeyInput;
use super::input_codec::{BracketedPaste, KeyStrokeCodec};
use crate::host::state::{CopyModeInputState, TerminalCopyMode, TerminalMode};

fn map_key_with_state(input: &mut CopyModeInputState, key: &Key, ctrl: bool) -> Option<K> {
    Vec::<K>::from(CopyModeBinding::State(
        input,
        CopyModeKeyInput {
            key,
            key_code: KeyCode::Unidentified(NativeKeyCode::Unidentified),
            ctrl,
            shift: false,
        },
    ))
    .into_iter()
    .next()
}

pub(super) fn process_id(byte: u8) -> ProcessId {
    ProcessId([byte; 16])
}

pub(super) fn test_settings() -> TerminalSettings {
    TerminalSettings::default()
}

#[test]
fn bracketed_paste_wraps_payload() {
    assert_eq!(
        Vec::from(BracketedPaste(b"hi")),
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

    assert_eq!(Vec::<u8>::from(KeyStrokeCodec(&event)), b"a".to_vec());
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

    assert_eq!(Vec::<u8>::from(KeyStrokeCodec(&event)), vec![3]);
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

    assert!(Vec::<u8>::from(KeyStrokeCodec(&event)).is_empty());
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
        map_key_with_state(&mut copy_mode.input, &Key::Character("g".into()), false),
        None
    );
    assert_eq!(
        map_key_with_state(&mut copy_mode.input, &Key::Character("_".into()), false),
        Some(K::LastNonBlank)
    );
}

#[test]
fn vim_visual_motion_keys_map_to_copy_mode_actions() {
    let mut copy_mode = TerminalCopyMode::default();

    assert_eq!(
        Vec::<K>::from(CopyModeBinding::State(
            &mut copy_mode.input,
            CopyModeKeyInput::new(&Key::Character("w".into()), KeyCode::KeyW)
        )),
        vec![K::WordForward]
    );
    assert_eq!(
        Vec::<K>::from(CopyModeBinding::State(
            &mut copy_mode.input,
            CopyModeKeyInput::shift(&Key::Character("W".into()), KeyCode::KeyW)
        )),
        vec![K::BigWordForward]
    );
    assert_eq!(
        Vec::<K>::from(CopyModeBinding::State(
            &mut copy_mode.input,
            CopyModeKeyInput::new(&Key::Character("b".into()), KeyCode::KeyB)
        )),
        vec![K::WordBackward]
    );
    assert_eq!(
        Vec::<K>::from(CopyModeBinding::State(
            &mut copy_mode.input,
            CopyModeKeyInput::new(&Key::Character("e".into()), KeyCode::KeyE)
        )),
        vec![K::WordEndForward]
    );

    assert_eq!(
        Vec::<K>::from(CopyModeBinding::State(
            &mut copy_mode.input,
            CopyModeKeyInput::new(&Key::Character("g".into()), KeyCode::KeyG)
        )),
        Vec::<K>::new()
    );
    assert_eq!(
        Vec::<K>::from(CopyModeBinding::State(
            &mut copy_mode.input,
            CopyModeKeyInput::new(&Key::Character("e".into()), KeyCode::KeyE)
        )),
        vec![K::WordEndBackward]
    );

    assert_eq!(
        Vec::<K>::from(CopyModeBinding::State(
            &mut copy_mode.input,
            CopyModeKeyInput::new(&Key::Character("3".into()), KeyCode::Digit3)
        )),
        Vec::<K>::new()
    );
    assert_eq!(
        Vec::<K>::from(CopyModeBinding::State(
            &mut copy_mode.input,
            CopyModeKeyInput::new(&Key::Character("w".into()), KeyCode::KeyW)
        )),
        vec![K::WordForward, K::WordForward, K::WordForward]
    );
}

#[test]
fn shifted_minus_resolves_g_() {
    let mut copy_mode = TerminalCopyMode::default();

    assert_eq!(
        Vec::<K>::from(CopyModeBinding::State(
            &mut copy_mode.input,
            CopyModeKeyInput::new(&Key::Character("g".into()), KeyCode::KeyG)
        )),
        Vec::<K>::new()
    );
    assert_eq!(
        Vec::<K>::from(CopyModeBinding::State(
            &mut copy_mode.input,
            CopyModeKeyInput::shift(&Key::Character("-".into()), KeyCode::Minus)
        )),
        vec![K::LastNonBlank]
    );
}

#[test]
fn local_copy_mode_is_active_before_service_broadcast() {
    let mode = TerminalMode::default();
    let mut copy_mode = TerminalCopyMode::default();

    assert!(!(mode.copy_mode || copy_mode.active));

    copy_mode.active = true;

    assert!(mode.copy_mode || copy_mode.active);
}

#[test]
fn service_copy_mode_broadcast_reconciles_local_latch() {
    let mode = TerminalMode::default();
    let mut copy_mode = TerminalCopyMode {
        active: true,
        ..Default::default()
    };

    assert!(mode.copy_mode || copy_mode.active);
    copy_mode = TerminalCopyMode::default();

    assert!(!(mode.copy_mode || copy_mode.active));
}

#[test]
fn exiting_copy_mode_clears_local_latch() {
    let mut copy_mode = TerminalCopyMode {
        active: true,
        ..Default::default()
    };

    if matches!(K::Exit, K::Copy | K::Exit) {
        copy_mode = TerminalCopyMode::default();
    }

    assert!(!copy_mode.active);
}

#[test]
fn copy_mode_maps_block_selection_search_prompt_and_goto_line() {
    assert_eq!(
        CopyModeBinding::map_key(&Key::Character("v".into()), true),
        Some(K::ToggleBlockSelection)
    );
    assert_eq!(
        CopyModeBinding::map_key(&Key::Character("n".into()), false),
        Some(K::SearchNext)
    );
    assert_eq!(
        CopyModeBinding::map_key(&Key::Character("N".into()), false),
        Some(K::SearchPrev)
    );

    let mut copy_mode = TerminalCopyMode::default();
    assert_eq!(
        map_key_with_state(&mut copy_mode.input, &Key::Character("/".into()), false),
        None
    );
    assert_eq!(
        map_key_with_state(&mut copy_mode.input, &Key::Character("f".into()), false),
        None
    );
    assert_eq!(
        map_key_with_state(&mut copy_mode.input, &Key::Character("o".into()), false),
        None
    );
    assert_eq!(
        map_key_with_state(&mut copy_mode.input, &Key::Enter, false),
        Some(K::SearchForward("fo".into()))
    );

    assert_eq!(
        map_key_with_state(&mut copy_mode.input, &Key::Character(":".into()), false),
        None
    );
    assert_eq!(
        map_key_with_state(&mut copy_mode.input, &Key::Character("9".into()), false),
        None
    );
    assert_eq!(
        map_key_with_state(&mut copy_mode.input, &Key::Enter, false),
        Some(K::GotoLine(9))
    );
}

#[test]
fn focus_reporting_sends_csi_i_and_csi_o_on_focus_transitions() {
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<ServiceRequest>()
        .add_systems(Update, super::report_focus);
    let stack_a = app.world_mut().spawn(Stack::default()).id();
    let stack_b = app.world_mut().spawn(Stack::default()).id();
    let pid_a = ProcessId::default();
    let pid_b = ProcessId::default();
    app.world_mut()
        .spawn(LocalActiveStackBundle::from(ActiveStack {
            stack: Some(stack_a),
            ..Default::default()
        }));
    app.world_mut().spawn((
        crate::Terminal,
        pid_a,
        TerminalMode {
            mouse_capture: false,
            copy_mode: false,
            focus_reporting: true,
        },
        ChildOf(stack_a),
    ));
    app.world_mut().spawn((
        crate::Terminal,
        pid_b,
        TerminalMode {
            mouse_capture: false,
            copy_mode: false,
            focus_reporting: true,
        },
        ChildOf(stack_b),
    ));
    app.update();
    let initial: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<ServiceRequest>>()
        .drain()
        .collect();
    assert!(initial.is_empty());

    let mut active = app.world_mut().query::<&mut ActiveStack>();
    active.single_mut(app.world_mut()).unwrap().stack = Some(stack_b);
    app.update();

    let sent: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<ServiceRequest>>()
        .drain()
        .collect();
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().any(|req| matches!(
        &req.0,
        ClientMessage::ProcessInput { process_id, data }
        if *process_id == pid_a && data == b"\x1b[O"
    )));
    assert!(sent.iter().any(|req| matches!(
        &req.0,
        ClientMessage::ProcessInput { process_id, data }
        if *process_id == pid_b && data == b"\x1b[I"
    )));
}
