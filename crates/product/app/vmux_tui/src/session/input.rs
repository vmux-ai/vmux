use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::ButtonState;
use bevy_input::keyboard::{Key, KeyCode, KeyboardInput, NativeKey};
use bevy_window::PrimaryWindow;
use vmux_api::protocol::ClientMessage;
use vmux_shortcut::PendingPrefix;
use vmux_transport::ServiceRequest;

use crate::input::{
    CopyModeParserState, CsiInput, DecodedCopyToken, DecodedKey, MouseEvent, RawKeyInput,
    TuiCopyModeState, TuiMouseInputPlugin,
};
use crate::terminal::TerminalDriver;
use crate::world::{CommandTracker, LayoutProjection, PowerOverlayState};

use super::SessionSet;
use super::modal_input::TuiModalInputPlugin;
use super::types::{PendingKey, TuiDisplay, TuiInputQueue, TuiModals, TuiPendingKey};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SessionInputSet {
    Stage,
    Mouse,
    Modal,
    CopyMode,
    Keyboard,
}

pub(super) struct TuiSessionInputPlugin;

impl Plugin for TuiSessionInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((TuiMouseInputPlugin, TuiModalInputPlugin))
            .configure_sets(
                PreUpdate,
                (
                    SessionInputSet::Stage,
                    SessionInputSet::Mouse,
                    SessionInputSet::Modal,
                    SessionInputSet::CopyMode,
                    SessionInputSet::Keyboard,
                )
                    .chain()
                    .in_set(SessionSet::Input),
            )
            .add_systems(
                PreUpdate,
                (
                    pop_chunk.in_set(SessionInputSet::Stage),
                    consume_copy_mode.in_set(SessionInputSet::CopyMode),
                    consume_keyboard.in_set(SessionInputSet::Keyboard),
                ),
            );
    }
}

fn pop_chunk(
    mut windows: Query<(&mut TuiDisplay, &mut TuiInputQueue, &TuiPendingKey), With<PrimaryWindow>>,
) {
    let Ok((mut display, mut queue, pending)) = windows.single_mut() else {
        return;
    };
    display.modal_closed = false;
    if pending.0.is_some() || queue.active.is_some() {
        return;
    }
    queue.active = queue.chunks.pop_front();
}

fn consume_copy_mode(
    mut windows: Query<
        (&mut TuiDisplay, &mut TuiInputQueue, &mut TuiCopyModeState),
        With<PrimaryWindow>,
    >,
    prefixes: Query<&PendingPrefix>,
    projection: LayoutProjection,
    mut drivers: Query<&mut TerminalDriver>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let Ok((mut display, mut queue, mut copy_state)) = windows.single_mut() else {
        return;
    };
    let was_pending = prefixes.iter().any(|p| p.accepted.is_some());
    let in_copy_mode = !was_pending && projection.focused_terminal_copy_mode();
    if !in_copy_mode {
        copy_state.parser = CopyModeParserState::default();
        return;
    }
    let Some((bytes, flush)) = queue.active.take() else {
        return;
    };
    let mut idx = 0usize;
    while idx < bytes.len() {
        let rest = &bytes[idx..];
        if !flush && (bool::from(CsiInput(rest)) || bool::from(RawKeyInput(rest))) {
            if let Ok(mut driver) = drivers.single_mut() {
                driver.pending_input.extend_from_slice(rest);
            }
            return;
        }
        if MouseEvent::try_from(rest).is_ok() {
            queue.chunks.push_front((rest.to_vec(), flush));
            return;
        }
        let Ok(decoded) = DecodedCopyToken::try_from((&mut copy_state.parser, rest)) else {
            break;
        };
        if let Some((_, pid)) = projection.focused_terminal() {
            for key in decoded.keys {
                service_requests.write(ServiceRequest(ClientMessage::CopyModeKey {
                    process_id: pid,
                    key,
                }));
            }
        }
        display.full_clear = true;
        idx += decoded.consumed;
    }
    if idx < bytes.len() {
        let remaining = if idx == 0 {
            bytes
        } else {
            bytes[idx..].to_vec()
        };
        queue.active = Some((remaining, flush));
    }
}

fn consume_keyboard(
    mut windows: Query<
        (
            Entity,
            &mut TuiDisplay,
            &mut TuiInputQueue,
            &mut TuiPendingKey,
        ),
        With<PrimaryWindow>,
    >,
    mut runtime: Query<(
        Option<&PendingPrefix>,
        Option<&mut CommandTracker>,
        Option<&mut TerminalDriver>,
    )>,
    projection: LayoutProjection,
    power: PowerOverlayState,
    mut modals: TuiModals,
    mut keyboard: ResMut<Messages<KeyboardInput>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let Ok((window, mut display, mut queue, mut pending)) = windows.single_mut() else {
        return;
    };
    display.modal_closed = false;
    let Some((bytes, flush)) = queue.active.take() else {
        return;
    };
    let (was_pending, was_repeating) = runtime
        .iter()
        .filter_map(|(p, _, _)| p)
        .find(|p| p.accepted.is_some())
        .map_or((false, false), |p| (true, p.repeating));
    let in_copy_mode = !was_pending && projection.focused_terminal_copy_mode();
    let (mut pty_batch, mut idx) = (Vec::new(), 0usize);
    while idx < bytes.len() {
        let rest = &bytes[idx..];
        if !flush && (bool::from(CsiInput(rest)) || bool::from(RawKeyInput(rest))) {
            if let Some(mut driver) = runtime.iter_mut().find_map(|(_, _, d)| d) {
                driver.pending_input.extend_from_slice(rest);
            }
            break;
        }
        if MouseEvent::try_from(rest).is_ok() {
            queue.chunks.push_front((rest.to_vec(), flush));
            break;
        }
        if let Ok(decoded) = DecodedKey::try_from(rest) {
            let slice = &rest[..decoded.consumed];
            idx += decoded.consumed;
            if was_pending || decoded.ctrl || decoded.alt || decoded.super_key {
                if let Some(mut tracker) = runtime.iter_mut().find_map(|(_, t, _)| t) {
                    tracker.dispatched = false;
                }
                keyboard.write_batch(Vec::<KeyCode>::from(decoded).into_iter().map(|key_code| {
                    KeyboardInput {
                        key_code,
                        logical_key: Key::Unidentified(NativeKey::Unidentified),
                        state: ButtonState::Pressed,
                        text: None,
                        repeat: false,
                        window,
                    }
                }));
                pending.0 = Some(PendingKey {
                    decoded,
                    slice: slice.to_vec(),
                    was_pending,
                    was_repeating,
                    released: false,
                });
                if idx < bytes.len() {
                    queue.chunks.push_front((bytes[idx..].to_vec(), flush));
                }
                break;
            }
            if !in_copy_mode {
                pty_batch.extend_from_slice(
                    Option::<Vec<u8>>::from(decoded).as_deref().unwrap_or(slice),
                );
            }
            continue;
        }
        let fallback = if rest.starts_with(b"\x1bO") && rest.len() >= 3 {
            3
        } else {
            1
        };
        let step = Option::<usize>::from(CsiInput(rest)).unwrap_or(fallback);
        if !in_copy_mode {
            pty_batch.extend_from_slice(&rest[..step]);
        }
        idx += step;
    }
    if !pty_batch.is_empty() {
        let data = mem::take(&mut pty_batch);
        let mut targets = if power.is_synchronized() {
            power.live_terminals()
        } else {
            Vec::new()
        };
        if targets.is_empty() {
            targets.extend(projection.focused_terminal());
        }
        for (terminal, pid) in targets {
            modals.clear_terminal_scroll(terminal, &projection);
            service_requests.write(ServiceRequest(ClientMessage::ProcessInput {
                process_id: pid,
                data: data.clone(),
            }));
        }
    }
}
