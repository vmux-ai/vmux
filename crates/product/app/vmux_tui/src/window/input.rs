use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::ButtonState;
use bevy_input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy_input::mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy_input::prelude::*;
use bevy_window::prelude::*;
use bevy_window::{CursorMoved, PrimaryWindow};
use vmux_contract::TuiWindow;

use crate::session::TuiInputQueue;

use super::TuiWindowSessions;
use super::raster::TuiCellMetrics;

pub(super) struct TuiWindowInputPlugin;

impl Plugin for TuiWindowInputPlugin {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query::<&TuiModifierState>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("TuiModifierState"), TuiModifierState::default()));
        }
        app.add_systems(
            PreUpdate,
            (
                forward_keyboard,
                (forward_cursor, forward_mouse_buttons, forward_mouse_wheel).chain(),
            ),
        );
    }
}

#[derive(Component, Default)]
struct TuiModifierState {
    super_left: bool,
    super_right: bool,
}

#[derive(Component, Clone, Copy, Debug)]
pub(super) struct TuiPointerState {
    pub cursor_cell: (u16, u16),
    pub left_pressed: bool,
}

impl Default for TuiPointerState {
    fn default() -> Self {
        Self {
            cursor_cell: (1, 1),
            left_pressed: false,
        }
    }
}

fn forward_keyboard(
    mut events: MessageReader<KeyboardInput>,
    mut focus_events: MessageReader<bevy_window::WindowFocused>,
    keys: Res<ButtonInput<KeyCode>>,
    mut modifiers: Query<&mut TuiModifierState>,
    windows: Query<(Entity, &Window), With<TuiWindow>>,
    mut sessions: NonSendMut<TuiWindowSessions>,
    mut commands: Commands,
) {
    let Ok(mut modifiers) = modifiers.single_mut() else {
        return;
    };
    for focus in focus_events.read() {
        if !focus.focused {
            modifiers.super_left = false;
            modifiers.super_right = false;
        }
    }
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    for event in events.read() {
        match event.key_code {
            KeyCode::SuperLeft => {
                modifiers.super_left = event.state == ButtonState::Pressed;
                continue;
            }
            KeyCode::SuperRight => {
                modifiers.super_right = event.state == ButtonState::Pressed;
                continue;
            }
            _ => {}
        }
        if event.state != ButtonState::Pressed {
            continue;
        }
        let super_key = modifiers.super_left || modifiers.super_right;
        let Ok((window_entity, window)) = windows.get(event.window) else {
            continue;
        };
        if !window.focused {
            continue;
        }
        if super_key && event.key_code == KeyCode::KeyW {
            if sessions.hosts.remove(&window_entity).is_some() {
                commands.entity(window_entity).try_despawn();
            }
            continue;
        }
        if super_key {
            continue;
        }
        let Some(host) = sessions.hosts.get_mut(&window_entity) else {
            continue;
        };
        let bytes = Vec::from(EncodedKeyInput {
            event,
            ctrl,
            alt,
            shift,
        });
        if !bytes.is_empty() {
            let world = host.app.world_mut();
            if let Ok(mut queue) = world
                .query_filtered::<&mut TuiInputQueue, With<PrimaryWindow>>()
                .single_mut(world)
            {
                queue.chunks.push_back((bytes, true));
            }
        }
    }
}

fn forward_cursor(
    mut moved: MessageReader<CursorMoved>,
    mut windows: Query<(Entity, &Window, &TuiCellMetrics, &mut TuiPointerState), With<TuiWindow>>,
    mut sessions: NonSendMut<TuiWindowSessions>,
) {
    for event in moved.read() {
        let Ok((window_entity, window, metrics, mut pointer)) = windows.get_mut(event.window)
        else {
            continue;
        };
        let Some(host) = sessions.hosts.get_mut(&window_entity) else {
            continue;
        };
        let scale = window.resolution.scale_factor().max(1.0);
        let (cw, ch) = (metrics.cell_w.max(1), metrics.cell_h.max(1));
        let col = ((event.position.x * scale) as usize / cw + 1) as u16;
        let row = ((event.position.y * scale) as usize / ch + 1) as u16;
        let prev = pointer.cursor_cell;
        pointer.cursor_cell = (col, row);
        if pointer.left_pressed && prev != (col, row) {
            let world = host.app.world_mut();
            if let Ok(mut queue) = world
                .query_filtered::<&mut TuiInputQueue, With<PrimaryWindow>>()
                .single_mut(world)
            {
                queue
                    .chunks
                    .push_back((format!("\x1b[<32;{col};{row}M").into_bytes(), true));
            }
        }
    }
    for (window_entity, window, _, mut pointer) in &mut windows {
        if !window.focused && pointer.left_pressed {
            pointer.left_pressed = false;
            if let Some(host) = sessions.hosts.get_mut(&window_entity) {
                let (col, row) = pointer.cursor_cell;
                let world = host.app.world_mut();
                if let Ok(mut queue) = world
                    .query_filtered::<&mut TuiInputQueue, With<PrimaryWindow>>()
                    .single_mut(world)
                {
                    queue
                        .chunks
                        .push_back((format!("\x1b[<0;{col};{row}m").into_bytes(), true));
                }
            }
        }
    }
}

fn forward_mouse_buttons(
    mut buttons: MessageReader<MouseButtonInput>,
    mut windows: Query<(Entity, &Window, &mut TuiPointerState), With<TuiWindow>>,
    mut sessions: NonSendMut<TuiWindowSessions>,
) {
    let focused_tui = windows
        .iter()
        .find_map(|(entity, window, _)| window.focused.then_some(entity));
    let Some(window_entity) = focused_tui else {
        buttons.clear();
        return;
    };
    let Ok((_, _, mut pointer)) = windows.get_mut(window_entity) else {
        buttons.clear();
        return;
    };
    let Some(host) = sessions.hosts.get_mut(&window_entity) else {
        buttons.clear();
        return;
    };
    for event in buttons.read() {
        if event.window != window_entity || event.button != MouseButton::Left {
            continue;
        }
        let (col, row) = pointer.cursor_cell;
        let seq = match event.state {
            ButtonState::Pressed => {
                pointer.left_pressed = true;
                format!("\x1b[<0;{col};{row}M").into_bytes()
            }
            ButtonState::Released => {
                pointer.left_pressed = false;
                format!("\x1b[<0;{col};{row}m").into_bytes()
            }
        };
        let world = host.app.world_mut();
        if let Ok(mut queue) = world
            .query_filtered::<&mut TuiInputQueue, With<PrimaryWindow>>()
            .single_mut(world)
        {
            queue.chunks.push_back((seq, true));
        }
    }
}

fn forward_mouse_wheel(
    mut wheels: MessageReader<MouseWheel>,
    windows: Query<(Entity, &Window, &TuiPointerState), With<TuiWindow>>,
    mut sessions: NonSendMut<TuiWindowSessions>,
) {
    let focused_tui = windows.iter().find_map(|(entity, window, pointer)| {
        window.focused.then_some((entity, pointer.cursor_cell))
    });
    let Some((window_entity, (col, row))) = focused_tui else {
        wheels.clear();
        return;
    };
    let Some(host) = sessions.hosts.get_mut(&window_entity) else {
        wheels.clear();
        return;
    };
    for event in wheels.read() {
        if event.window != window_entity {
            continue;
        }
        let delta = match event.unit {
            MouseScrollUnit::Line => event.y,
            MouseScrollUnit::Pixel => event.y / 16.0,
        };
        let seq = if delta > 0.1 {
            Some(format!("\x1b[<64;{col};{row}M").into_bytes())
        } else if delta < -0.1 {
            Some(format!("\x1b[<65;{col};{row}M").into_bytes())
        } else {
            None
        };
        if let Some(bytes) = seq {
            let world = host.app.world_mut();
            if let Ok(mut queue) = world
                .query_filtered::<&mut TuiInputQueue, With<PrimaryWindow>>()
                .single_mut(world)
            {
                queue.chunks.push_back((bytes, true));
            }
        }
    }
}

#[derive(Clone, Copy)]
struct EncodedKeyInput<'a> {
    event: &'a KeyboardInput,
    ctrl: bool,
    alt: bool,
    shift: bool,
}

impl From<EncodedKeyInput<'_>> for Vec<u8> {
    fn from(input: EncodedKeyInput<'_>) -> Self {
        let EncodedKeyInput {
            event,
            ctrl,
            alt,
            shift,
        } = input;
        if ctrl {
            let ctrl_byte = match event.key_code {
                KeyCode::KeyA => Some(1),
                KeyCode::KeyB => Some(2),
                KeyCode::KeyC => Some(3),
                KeyCode::KeyD => Some(4),
                KeyCode::KeyE => Some(5),
                KeyCode::KeyF => Some(6),
                KeyCode::KeyG => Some(7),
                KeyCode::KeyH => Some(8),
                KeyCode::KeyI => Some(9),
                KeyCode::KeyJ => Some(10),
                KeyCode::KeyK => Some(11),
                KeyCode::KeyL => Some(12),
                KeyCode::KeyM => Some(13),
                KeyCode::KeyN => Some(14),
                KeyCode::KeyO => Some(15),
                KeyCode::KeyP => Some(16),
                KeyCode::KeyQ => Some(17),
                KeyCode::KeyR => Some(18),
                KeyCode::KeyS => Some(19),
                KeyCode::KeyT => Some(20),
                KeyCode::KeyU => Some(21),
                KeyCode::KeyV => Some(22),
                KeyCode::KeyW => Some(23),
                KeyCode::KeyX => Some(24),
                KeyCode::KeyY => Some(25),
                KeyCode::KeyZ => Some(26),
                _ => None,
            };
            if let Some(byte) = ctrl_byte {
                return if alt { vec![0x1b, byte] } else { vec![byte] };
            }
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
        let text =
            event
                .text
                .as_deref()
                .filter(|t| !t.is_empty())
                .or_else(|| match &event.logical_key {
                    Key::Character(t) if !t.is_empty() => Some(t.as_str()),
                    _ => None,
                });
        if let Some(text) = text {
            let mut out = Vec::new();
            if alt {
                out.push(0x1b);
            }
            out.extend_from_slice(text.as_bytes());
            return out;
        }
        Vec::new()
    }
}
