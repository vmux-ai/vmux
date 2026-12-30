use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_input::ButtonState;
use bevy_input::keyboard::{Key, KeyCode, KeyboardInput, NativeKey};
use bevy_window::PrimaryWindow;
use vmux_api::protocol::ClientMessage;
use vmux_command::CommandInvocation;
use vmux_setting::SettingsSaveRequest;
use vmux_shortcut::PendingPrefix;
use vmux_space::SpaceConfig;
use vmux_terminal::{DeletePasteBufferRequest, PasteBufferEntityRequest};
use vmux_transport::ServiceRequest;

use crate::input::{
    CsiInput, DecodedKey, MouseEvent, MouseWindow, PowerModalInput, PromptExecContext, RawKeyInput,
    TuiBufferPicker, TuiCopyModeState, TuiMouseRouter,
};
use crate::terminal::TerminalDriver;
use crate::world::{
    BootConfig, CommandTracker, LayoutProjection, PowerOverlayState, TerminalProcessLookup,
};

use super::SessionSet;
use super::types::{PendingKey, TuiDisplay, TuiInputQueue, TuiModals, TuiPendingKey};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SessionInputSet {
    Stage,
    Mouse,
    Modal,
    CopyMode,
    Keyboard,
}

pub(super) struct TuiSessionInputPlugin;

impl Plugin for TuiSessionInputPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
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
                consume_mouse.in_set(SessionInputSet::Mouse),
                consume_modal_keys.in_set(SessionInputSet::Modal),
                consume_copy_mode.in_set(SessionInputSet::CopyMode),
                consume_keyboard.in_set(SessionInputSet::Keyboard),
            ),
        );
    }
}

#[derive(SystemParam)]
pub(super) struct TuiInputWriters<'w, 's> {
    pub(super) keyboard: ResMut<'w, Messages<KeyboardInput>>,
    pub(super) tracker: Query<'w, 's, &'static mut CommandTracker>,
    driver: Query<'w, 's, &'static mut TerminalDriver>,
    power: PowerOverlayState<'w, 's>,
    pub(super) service_requests: MessageWriter<'w, ServiceRequest>,
}

impl TuiInputWriters<'_, '_> {
    fn retain_incomplete(&mut self, rest: &[u8], flush: bool) -> bool {
        let incomplete = !flush
            && (CsiInput(rest).is_incomplete_escape() || RawKeyInput(rest).is_incomplete_utf8());
        if incomplete && let Ok(mut driver) = self.driver.single_mut() {
            driver.pending_input.extend_from_slice(rest);
        }
        incomplete
    }

    fn trigger_pending(
        &mut self,
        window: Entity,
        decoded: &DecodedKey,
        pty_batch: &mut Vec<u8>,
        projection: &LayoutProjection,
        modals: &mut TuiModals,
    ) {
        self.flush_pty(pty_batch, projection, modals);
        if let Ok(mut tracker) = self.tracker.single_mut() {
            tracker.dispatched = false;
        }
        self.keyboard
            .write_batch(Vec::<KeyCode>::from(*decoded).into_iter().map(|key_code| {
                KeyboardInput {
                    key_code,
                    logical_key: Key::Unidentified(NativeKey::Unidentified),
                    state: ButtonState::Pressed,
                    text: None,
                    repeat: false,
                    window,
                }
            }));
    }

    pub(super) fn flush_pty(
        &mut self,
        batch: &mut Vec<u8>,
        projection: &LayoutProjection,
        modals: &mut TuiModals,
    ) {
        if batch.is_empty() {
            return;
        }
        let data = mem::take(batch);
        let mut targets = if self.power.is_synchronized() {
            self.power.live_terminals()
        } else {
            Vec::new()
        };
        if targets.is_empty() {
            targets.extend(projection.focused_terminal());
        }
        for (terminal, pid) in targets {
            modals.clear_terminal_scroll(terminal, projection);
            self.service_requests
                .write(ServiceRequest(ClientMessage::ProcessInput {
                    process_id: pid,
                    data: data.clone(),
                }));
        }
    }
}

#[derive(SystemParam)]
struct TuiModalWriters<'w, 's> {
    boot: Query<'w, 's, &'static BootConfig>,
    space_config: Query<'w, 's, &'static mut SpaceConfig>,
    driver: Query<'w, 's, &'static mut TerminalDriver>,
    power_modals: PowerModalInput<'w, 's>,
    command_invocations: MessageWriter<'w, CommandInvocation>,
    settings_saves: MessageWriter<'w, SettingsSaveRequest>,
    paste_buffer_entities: MessageWriter<'w, PasteBufferEntityRequest>,
    delete_buffer_entities: MessageWriter<'w, DeletePasteBufferRequest>,
    service_requests: MessageWriter<'w, ServiceRequest>,
}

impl TuiModalWriters<'_, '_> {
    fn retain_incomplete(&mut self, rest: &[u8], flush: bool) -> bool {
        let incomplete = !flush
            && (CsiInput(rest).is_incomplete_escape() || RawKeyInput(rest).is_incomplete_utf8());
        if incomplete && let Ok(mut driver) = self.driver.single_mut() {
            driver.pending_input.extend_from_slice(rest);
        }
        incomplete
    }

    fn try_consume(
        &mut self,
        prompt_ctx: &mut PromptExecContext,
        rest: &[u8],
        display: &mut TuiDisplay,
        projection: &LayoutProjection,
        modals: &mut TuiModals,
        buffer_picker: &mut TuiBufferPicker,
    ) -> Option<usize> {
        if let Some(consumed) = self.power_modals.handle(rest, display) {
            return Some(consumed);
        }
        if let Some(consumed) = buffer_picker.handle_key(
            rest,
            display,
            &mut self.paste_buffer_entities,
            &mut self.delete_buffer_entities,
        ) {
            return Some(consumed);
        }
        let Ok(boot) = self.boot.single() else {
            return None;
        };
        let Ok(mut space_config) = self.space_config.single_mut() else {
            return None;
        };
        modals.handle_modal_key(
            prompt_ctx,
            rest,
            display,
            boot,
            projection,
            &mut space_config,
            (
                &mut self.settings_saves,
                &mut self.command_invocations,
                &mut self.service_requests,
            ),
        )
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

fn consume_mouse(
    mut windows: Query<MouseWindow, With<PrimaryWindow>>,
    mut drivers: Query<&mut TerminalDriver>,
    mut router: TuiMouseRouter,
) {
    let Ok(mut win) = windows.single_mut() else {
        return;
    };
    let Some((mut bytes, flush)) = win.queue.active.take() else {
        return;
    };
    let mut idx = 0usize;
    while idx < bytes.len() {
        if win.display.modal_closed {
            win.queue.chunks.push_front((bytes[idx..].to_vec(), flush));
            return;
        }
        let rest = &bytes[idx..];
        let incomplete = !flush
            && (CsiInput(rest).is_incomplete_escape() || RawKeyInput(rest).is_incomplete_utf8());
        if incomplete {
            if let Ok(mut driver) = drivers.single_mut() {
                driver.pending_input.extend_from_slice(rest);
            }
            return;
        }
        let Some(mouse) = MouseEvent::parse(rest) else {
            break;
        };
        idx += mouse.consumed;
        if router.try_modal_or_drag(&mouse, &mut win) {
            continue;
        }
        if let Some(anchor) = win.text_drag.active {
            let in_copy = router.projection.focused_terminal_copy_mode();
            let (next, handled, msgs) = anchor.step(&mouse, in_copy);
            win.text_drag.active = next;
            router
                .service_requests
                .write_batch(msgs.into_iter().map(ServiceRequest));
            if handled {
                continue;
            }
        }
        if mouse.button == 64 || mouse.button == 65 {
            if let Some((_, pane)) = router.modals.pane_at(mouse.col, mouse.row)
                && let Some(terminal) = pane.terminal
            {
                let pane_gap = router
                    .layout_settings
                    .iter()
                    .next()
                    .is_some_and(|settings| settings.pane.gap > 0.0);
                let lookup = TerminalProcessLookup(&router.projection);
                let up = mouse.button == 64;
                if lookup.forwards_mouse_wheel(terminal)
                    && let Some(process_id) = lookup.process_id(terminal)
                {
                    let inset = u16::from(pane_gap);
                    let col = mouse.col.saturating_sub(pane.rect.x.saturating_add(inset));
                    let row = mouse.row.saturating_sub(pane.rect.y.saturating_add(inset));
                    router
                        .modals
                        .clear_terminal_scroll(terminal, &router.projection);
                    router
                        .service_requests
                        .write(ServiceRequest(ClientMessage::MouseWheel {
                            process_id,
                            up,
                            col,
                            row,
                            modifiers: 0,
                        }));
                } else {
                    let delta = if up { -3 } else { 3 };
                    let pane_rows = pane.rect.pty_size(pane_gap).1;
                    router
                        .modals
                        .scroll_terminal(terminal, delta, pane_rows, &router.projection);
                }
            }
            continue;
        }
        router.route(&mouse, &mut win);
    }
    if idx < bytes.len() {
        bytes.drain(..idx);
        win.queue.active = Some((bytes, flush));
    }
}

fn consume_modal_keys(
    mut windows: Query<(&mut TuiDisplay, &mut TuiInputQueue), With<PrimaryWindow>>,
    projection: LayoutProjection,
    mut modal_writers: TuiModalWriters,
    mut modals: TuiModals,
    mut prompt_ctx: PromptExecContext,
    mut buffer_picker: TuiBufferPicker,
) {
    let Ok((mut display, mut queue)) = windows.single_mut() else {
        return;
    };
    let Some((bytes, flush)) = queue.active.take() else {
        return;
    };
    let mut idx = 0usize;
    while idx < bytes.len() {
        if display.modal_closed {
            queue.chunks.push_front((bytes[idx..].to_vec(), flush));
            return;
        }
        let rest = &bytes[idx..];
        if modal_writers.retain_incomplete(rest, flush) {
            return;
        }
        if MouseEvent::parse(rest).is_some() {
            queue.chunks.push_front((rest.to_vec(), flush));
            return;
        }
        let Some(consumed) = modal_writers.try_consume(
            &mut prompt_ctx,
            rest,
            &mut display,
            &projection,
            &mut modals,
            &mut buffer_picker,
        ) else {
            break;
        };
        idx += consumed;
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
        copy_state.parser.reset();
        return;
    }
    let Some((bytes, flush)) = queue.active.take() else {
        return;
    };
    let mut idx = 0usize;
    while idx < bytes.len() {
        let rest = &bytes[idx..];
        if !flush
            && (CsiInput(rest).is_incomplete_escape() || RawKeyInput(rest).is_incomplete_utf8())
        {
            if let Ok(mut driver) = drivers.single_mut() {
                driver.pending_input.extend_from_slice(rest);
            }
            return;
        }
        if MouseEvent::parse(rest).is_some() {
            queue.chunks.push_front((rest.to_vec(), flush));
            return;
        }
        let Some((keys, consumed)) = copy_state.parser.parse_bytes(rest) else {
            break;
        };
        if let Some((_, pid)) = projection.focused_terminal() {
            for key in keys {
                service_requests.write(ServiceRequest(ClientMessage::CopyModeKey {
                    process_id: pid,
                    key,
                }));
            }
        }
        display.full_clear = true;
        idx += consumed;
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
    prefixes: Query<&PendingPrefix>,
    projection: LayoutProjection,
    mut writers: TuiInputWriters,
    mut modals: TuiModals,
) {
    let Ok((window, mut display, mut queue, mut pending)) = windows.single_mut() else {
        return;
    };
    display.modal_closed = false;
    let Some((bytes, flush)) = queue.active.take() else {
        return;
    };
    let (was_pending, was_repeating) = prefixes
        .iter()
        .find(|p| p.accepted.is_some())
        .map_or((false, false), |p| (true, p.repeating));
    let in_copy_mode = !was_pending && projection.focused_terminal_copy_mode();
    let (mut pty_batch, mut idx) = (Vec::new(), 0usize);
    while idx < bytes.len() {
        let rest = &bytes[idx..];
        if writers.retain_incomplete(rest, flush) {
            break;
        }
        if MouseEvent::parse(rest).is_some() {
            queue.chunks.push_front((rest.to_vec(), flush));
            break;
        }
        if let Some(decoded) = DecodedKey::parse(rest) {
            let slice = &rest[..decoded.consumed];
            idx += decoded.consumed;
            if was_pending || decoded.ctrl || decoded.alt || decoded.super_key {
                writers.trigger_pending(window, &decoded, &mut pty_batch, &projection, &mut modals);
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
        let step = CsiInput(rest).csi_len().unwrap_or(fallback);
        if !in_copy_mode {
            pty_batch.extend_from_slice(&rest[..step]);
        }
        idx += step;
    }
    writers.flush_pty(&mut pty_batch, &projection, &mut modals);
}
