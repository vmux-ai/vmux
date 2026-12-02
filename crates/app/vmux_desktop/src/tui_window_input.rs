use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::input::mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::window::CursorMoved;
use vmux_ecs::TuiWindow;

use crate::tui_window::TuiWindowSessions;

pub(crate) struct TuiWindowInputPlugin;

impl Plugin for TuiWindowInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, (forward_keyboard, forward_pointer));
    }
}

fn forward_keyboard(
    mut events: MessageReader<KeyboardInput>,
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<(Entity, &Window), With<TuiWindow>>,
    mut sessions: NonSendMut<TuiWindowSessions>,
    mut commands: Commands,
) {
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    let super_key = keys.any_pressed([KeyCode::SuperLeft, KeyCode::SuperRight]);
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    for event in events.read() {
        if event.state != ButtonState::Pressed {
            continue;
        }
        let Ok((window_entity, window)) = windows.get(event.window) else {
            continue;
        };
        if !window.focused {
            continue;
        }
        if super_key && event.key_code == KeyCode::KeyW {
            sessions.map.remove(&window_entity);
            commands.entity(window_entity).despawn();
            continue;
        }
        let Some(runtime) = sessions.map.get_mut(&window_entity) else {
            continue;
        };
        let bytes = encode_key(event, ctrl, alt, shift);
        if !bytes.is_empty() {
            runtime.host.push_input(bytes);
        }
    }
}

fn forward_pointer(
    mut moved: MessageReader<CursorMoved>,
    mut buttons: MessageReader<MouseButtonInput>,
    mut wheels: MessageReader<MouseWheel>,
    windows: Query<(Entity, &Window), With<TuiWindow>>,
    mut sessions: NonSendMut<TuiWindowSessions>,
) {
    for event in moved.read() {
        let Ok((window_entity, window)) = windows.get(event.window) else {
            continue;
        };
        let Some(runtime) = sessions.map.get_mut(&window_entity) else {
            continue;
        };
        let scale = window.resolution.scale_factor().max(1.0);
        let (cw, ch) = runtime.raster.cell_size();
        let col = ((event.position.x * scale) as usize / cw + 1) as u16;
        let row = ((event.position.y * scale) as usize / ch + 1) as u16;
        let prev = runtime.cursor_cell;
        runtime.cursor_cell = (col, row);
        if runtime.left_pressed && prev != (col, row) {
            runtime
                .host
                .push_input(format!("\x1b[<32;{col};{row}M").into_bytes());
        }
    }
    let focused_tui = windows
        .iter()
        .find_map(|(entity, window)| window.focused.then_some(entity));
    if let Some(window_entity) = focused_tui
        && let Some(runtime) = sessions.map.get_mut(&window_entity)
    {
        for event in buttons.read() {
            if event.button != MouseButton::Left {
                continue;
            }
            let (col, row) = runtime.cursor_cell;
            match event.state {
                ButtonState::Pressed => {
                    runtime.left_pressed = true;
                    runtime
                        .host
                        .push_input(format!("\x1b[<0;{col};{row}M").into_bytes());
                }
                ButtonState::Released => {
                    runtime.left_pressed = false;
                    runtime
                        .host
                        .push_input(format!("\x1b[<0;{col};{row}m").into_bytes());
                }
            }
        }
        for event in wheels.read() {
            let (col, row) = runtime.cursor_cell;
            let delta = match event.unit {
                MouseScrollUnit::Line => event.y,
                MouseScrollUnit::Pixel => event.y / 16.0,
            };
            if delta > 0.1 {
                runtime
                    .host
                    .push_input(format!("\x1b[<64;{col};{row}M").into_bytes());
            } else if delta < -0.1 {
                runtime
                    .host
                    .push_input(format!("\x1b[<65;{col};{row}M").into_bytes());
            }
        }
    }
}

fn encode_key(event: &KeyboardInput, ctrl: bool, alt: bool, shift: bool) -> Vec<u8> {
    if ctrl && let Some(byte) = ctrl_letter(event.key_code) {
        return if alt { vec![0x1b, byte] } else { vec![byte] };
    }
    let special: Option<&[u8]> = match event.key_code {
        KeyCode::Enter | KeyCode::NumpadEnter => Some(b"\r"),
        KeyCode::Tab => Some(if shift { b"\x1b[Z" } else { b"\t" }),
        KeyCode::Backspace => Some(b"\x7f"),
        KeyCode::Escape => Some(b"\x1b"),
        KeyCode::ArrowUp => Some(b"\x1b[A"),
        KeyCode::ArrowDown => Some(b"\x1b[B"),
        KeyCode::ArrowRight => Some(b"\x1b[C"),
        KeyCode::ArrowLeft => Some(b"\x1b[D"),
        KeyCode::Home => Some(b"\x1b[H"),
        KeyCode::End => Some(b"\x1b[F"),
        KeyCode::PageUp => Some(b"\x1b[5~"),
        KeyCode::PageDown => Some(b"\x1b[6~"),
        KeyCode::Delete => Some(b"\x1b[3~"),
        _ => None,
    };
    if let Some(seq) = special {
        return seq.to_vec();
    }
    if let Some(text) = &event.text
        && !text.is_empty()
    {
        let mut out = Vec::new();
        if alt {
            out.push(0x1b);
        }
        out.extend_from_slice(text.as_bytes());
        return out;
    }
    if let Key::Character(text) = &event.logical_key
        && !text.is_empty()
    {
        let mut out = Vec::new();
        if alt {
            out.push(0x1b);
        }
        out.extend_from_slice(text.as_bytes());
        return out;
    }
    Vec::new()
}

fn ctrl_letter(code: KeyCode) -> Option<u8> {
    let idx = match code {
        KeyCode::KeyA => 1,
        KeyCode::KeyB => 2,
        KeyCode::KeyC => 3,
        KeyCode::KeyD => 4,
        KeyCode::KeyE => 5,
        KeyCode::KeyF => 6,
        KeyCode::KeyG => 7,
        KeyCode::KeyH => 8,
        KeyCode::KeyI => 9,
        KeyCode::KeyJ => 10,
        KeyCode::KeyK => 11,
        KeyCode::KeyL => 12,
        KeyCode::KeyM => 13,
        KeyCode::KeyN => 14,
        KeyCode::KeyO => 15,
        KeyCode::KeyP => 16,
        KeyCode::KeyQ => 17,
        KeyCode::KeyR => 18,
        KeyCode::KeyS => 19,
        KeyCode::KeyT => 20,
        KeyCode::KeyU => 21,
        KeyCode::KeyV => 22,
        KeyCode::KeyW => 23,
        KeyCode::KeyX => 24,
        KeyCode::KeyY => 25,
        KeyCode::KeyZ => 26,
        _ => return None,
    };
    Some(idx)
}
