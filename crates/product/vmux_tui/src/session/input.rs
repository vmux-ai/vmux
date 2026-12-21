use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use vmux_api::protocol::ClientMessage;
use vmux_command::{CommandInvocation, ReadCommandRequests};
use vmux_ecs::service::{ServiceRequest, ServiceUnavailable};
use vmux_layout::settings::LayoutSettings;
use vmux_setting::{AppearanceSettings, ResolvedColorScheme, ResolvedScheme, SettingsSaveRequest};
use vmux_shortcut::PendingPrefix;
use vmux_space::SpaceConfig;
use vmux_terminal::{
    BufferPickerOpenRequested, DeletePasteBufferEntityRequest, PasteBufferEntityRequest,
};

use crate::driver::terminal::{TerminalDriver, TerminalDriverMut};
use crate::input::{
    CsiInput, DecodedKey, MouseEvent, PowerModalInput, PromptExecContext, RawKeyInput,
    TuiBufferPicker, TuiCopyModeState, TuiMouseRouter,
};
use crate::navigator::NavigatorMode;
use crate::render::HitMap;
use crate::theme::ThemeStore;
use crate::world::{BootConfig, CommandTracker, LayoutProjection, PowerOverlayState};

use super::SessionSet;
use super::types::{
    CommandPromptHistory, PaneResizeDrag, PendingKey, PowerModalSpawner, SidebarResizeDrag,
    TuiDisplay, TuiInputQueue, TuiModals, TuiPendingKey, TuiTextSelectDrag,
};

pub(super) struct TuiSessionInputPlugin;

impl Plugin for TuiSessionInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, process_queued.in_set(SessionSet::Input))
            .add_systems(
                Update,
                (
                    evaluate_pending_key.after(ReadCommandRequests),
                    sync_events.after(evaluate_pending_key),
                ),
            );
    }
}

#[derive(SystemParam)]
struct TuiInputWriters<'w, 's> {
    keyboard: ResMut<'w, Messages<KeyboardInput>>,
    tracker: ResMut<'w, CommandTracker>,
    power: PowerOverlayState<'w, 's>,
    service_requests: MessageWriter<'w, ServiceRequest>,
}

#[derive(SystemParam)]
struct TuiModalWriters<'w, 's> {
    boot: Res<'w, BootConfig>,
    space_config: ResMut<'w, SpaceConfig>,
    driver: Option<ResMut<'w, TerminalDriver>>,
    power_modals: PowerModalInput<'w, 's>,
    command_invocations: MessageWriter<'w, CommandInvocation>,
    settings_saves: MessageWriter<'w, SettingsSaveRequest>,
    paste_buffer_entities: MessageWriter<'w, PasteBufferEntityRequest>,
    delete_buffer_entities: MessageWriter<'w, DeletePasteBufferEntityRequest>,
}

impl TuiModalWriters<'_, '_> {
    fn retain_incomplete(&mut self, rest: &[u8], flush: bool) -> bool {
        let incomplete = !flush
            && (CsiInput(rest).is_incomplete_escape() || RawKeyInput(rest).is_incomplete_utf8());
        if incomplete && let Some(driver) = self.driver.as_mut() {
            TerminalDriverMut(driver).retain_tail(rest);
        }
        incomplete
    }

    #[allow(clippy::too_many_arguments)]
    fn try_consume(
        &mut self,
        prompt_ctx: &mut PromptExecContext,
        rest: &[u8],
        display: &mut TuiDisplay,
        projection: &LayoutProjection,
        modals: &mut TuiModals,
        buffer_picker: &mut TuiBufferPicker,
        service_requests: &mut MessageWriter<ServiceRequest>,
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
        modals.handle_modal_key(
            prompt_ctx,
            rest,
            display,
            &self.boot,
            projection,
            &mut self.space_config,
            &mut self.settings_saves,
            &mut self.command_invocations,
            service_requests,
        )
    }
}

impl TuiInputWriters<'_, '_> {
    fn flush_pty(
        &mut self,
        batch: &mut Vec<u8>,
        projection: &LayoutProjection,
        modals: &mut TuiModals,
    ) {
        if batch.is_empty() {
            return;
        }
        let data = std::mem::take(batch);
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

    fn copy_mode_key(
        &mut self,
        bytes: &[u8],
        copy_state: &mut TuiCopyModeState,
        projection: &LayoutProjection,
    ) -> Option<usize> {
        let (keys, consumed) = copy_state.parser.parse_bytes(bytes)?;
        if let Some((_, pid)) = projection.focused_terminal() {
            for key in keys {
                self.service_requests
                    .write(ServiceRequest(ClientMessage::CopyModeKey {
                        process_id: pid,
                        key,
                    }));
            }
        }
        Some(consumed)
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_key_bytes(
        &mut self,
        window: Entity,
        bytes: &[u8],
        idx: &mut usize,
        flush: bool,
        (was_pending, was_repeating, in_copy_mode): (bool, bool, bool),
        pty_batch: &mut Vec<u8>,
        queue: &mut TuiInputQueue,
        projection: &LayoutProjection,
        modals: &mut TuiModals,
        pending: &mut TuiPendingKey,
    ) -> bool {
        let rest = &bytes[*idx..];
        if let Some(decoded) = DecodedKey::parse(rest) {
            let slice = &rest[..decoded.consumed];
            *idx += decoded.consumed;
            if was_pending || decoded.ctrl || decoded.alt || decoded.super_key {
                self.flush_pty(pty_batch, projection, modals);
                self.tracker.dispatched = false;
                self.keyboard
                    .write_batch(decoded.keyboard_events(ButtonState::Pressed, window));
                pending.0 = Some(PendingKey {
                    decoded,
                    slice: slice.to_vec(),
                    was_pending,
                    was_repeating,
                    released: false,
                });
                if *idx < bytes.len() {
                    queue.chunks.push_front((bytes[*idx..].to_vec(), flush));
                }
                return true;
            }
            if !in_copy_mode {
                pty_batch.extend_from_slice(&decoded.pty_bytes(slice));
            }
            return false;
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
        *idx += step;
        false
    }
}

type InputWindow<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut TuiDisplay,
        &'static mut TuiInputQueue,
        &'static mut TuiPendingKey,
        &'static HitMap,
        &'static mut SidebarResizeDrag,
        &'static mut PaneResizeDrag,
        &'static mut TuiTextSelectDrag,
        &'static mut TuiCopyModeState,
    ),
    With<PrimaryWindow>,
>;

#[allow(clippy::too_many_arguments)]
fn process_queued(
    mut windows: InputWindow,
    layout_settings: Res<LayoutSettings>,
    projection: LayoutProjection,
    prefixes: Query<&PendingPrefix>,
    mut writers: TuiInputWriters,
    mut modal_writers: TuiModalWriters,
    mut mouse_router: TuiMouseRouter,
    mut modals: TuiModals,
    mut prompt_ctx: PromptExecContext,
    mut buffer_picker: TuiBufferPicker,
) {
    let Ok((
        window,
        mut display,
        mut queue,
        mut pending,
        hits,
        mut sidebar_drag,
        mut pane_drag,
        mut text_drag,
        mut copy_state,
    )) = windows.single_mut()
    else {
        return;
    };
    if pending.0.is_some() {
        return;
    }
    let Some((bytes, flush)) = queue.chunks.pop_front() else {
        return;
    };
    let (was_pending, was_repeating) = prefixes
        .iter()
        .find(|p| p.accepted.is_some())
        .map_or((false, false), |p| (true, p.repeating));
    let in_copy_mode = !was_pending && projection.focused_terminal_copy_mode();
    if !in_copy_mode {
        copy_state.parser.reset();
    }
    let (mut pty_batch, mut idx) = (Vec::new(), 0usize);
    while idx < bytes.len() {
        if display.modal_closed {
            display.modal_closed = false;
            if idx < bytes.len() {
                queue.chunks.push_front((bytes[idx..].to_vec(), flush));
            }
            break;
        }
        let rest = &bytes[idx..];
        if modal_writers.retain_incomplete(rest, flush) {
            break;
        }
        if let Some(mouse) = MouseEvent::parse(rest) {
            modals.handle_mouse(
                &mouse,
                &mut display,
                hits,
                &mut sidebar_drag,
                &mut pane_drag,
                &mut text_drag,
                &modal_writers.boot,
                &layout_settings,
                &projection,
                &mut mouse_router,
                &mut writers.service_requests,
            );
            idx += mouse.consumed;
            continue;
        }
        if let Some(consumed) = modal_writers.try_consume(
            &mut prompt_ctx,
            rest,
            &mut display,
            &projection,
            &mut modals,
            &mut buffer_picker,
            &mut writers.service_requests,
        ) {
            idx += consumed;
            continue;
        }
        if in_copy_mode
            && let Some(consumed) = writers.copy_mode_key(rest, &mut copy_state, &projection)
        {
            display.full_clear = true;
            idx += consumed;
            continue;
        }
        if writers.dispatch_key_bytes(
            window,
            &bytes,
            &mut idx,
            flush,
            (was_pending, was_repeating, in_copy_mode),
            &mut pty_batch,
            &mut queue,
            &projection,
            &mut modals,
            &mut pending,
        ) {
            break;
        }
    }
    display.modal_closed = false;
    writers.flush_pty(&mut pty_batch, &projection, &mut modals);
}

#[allow(clippy::too_many_arguments)]
fn evaluate_pending_key(
    mut windows: Query<(Entity, &mut TuiDisplay, &mut TuiPendingKey), With<PrimaryWindow>>,
    prefixes: Query<&PendingPrefix>,
    boot: Res<BootConfig>,
    mut layout_settings: ResMut<LayoutSettings>,
    projection: LayoutProjection,
    mut writers: TuiInputWriters,
    mut modals: TuiModals,
    prompt_history: Res<CommandPromptHistory>,
    mut buffer_picker: TuiBufferPicker,
    mut command_invocations: MessageWriter<CommandInvocation>,
) {
    let Ok((window, mut display, mut pending)) = windows.single_mut() else {
        return;
    };
    let Some(state) = pending.0.as_mut() else {
        return;
    };
    if !state.released {
        writers
            .keyboard
            .write_batch(state.decoded.keyboard_events(ButtonState::Released, window));
        state.released = true;
        return;
    }
    let state = pending.0.take().unwrap();
    let now_pending = prefixes.iter().any(|prefix| prefix.accepted.is_some());
    let bare = !state.decoded.ctrl && !state.decoded.alt && !state.decoded.super_key;
    let cancelled_with_escape =
        state.was_pending && !now_pending && bare && state.decoded.key == KeyCode::Escape;
    if writers.tracker.dispatched || now_pending || cancelled_with_escape {
        display.full_clear = true;
    } else if state.was_pending && !state.was_repeating && bare {
        match state.decoded.pty_bytes(&state.slice).as_slice() {
            [b'd'] => display.exit = Some(Ok(())),
            [b','] => modals.open_settings(&mut display),
            [b'e'] => {
                let dir = projection.active_project_dir(&boot.cwd);
                modals.open_navigator(dir, NavigatorMode::Explore, &mut display);
            }
            [b'b'] => {
                command_invocations
                    .write(CommandInvocation::new(Entity::PLACEHOLDER, "toggle_layout"));
                display.full_clear = true;
            }
            [b'u'] => {
                display.bar_position = display.bar_position.toggle();
                let _ = ThemeStore::save_bar_position(display.bar_position);
                display.full_clear = true;
            }
            [b'g'] => {
                layout_settings.pane.gap = if layout_settings.pane.gap > 0.0 {
                    0.0
                } else {
                    8.0
                };
                display.full_clear = true;
            }
            [b't'] => {
                display.theme = display.theme.next();
                display.explicit_theme = true;
                let _ = ThemeStore::save(display.theme);
                display.full_clear = true;
            }
            [b':'] => {
                buffer_picker.close_all();
                modals.open_command_prompt(&prompt_history.entries, &mut display);
            }
            [b'['] => {
                if let Some((terminal, pid)) = projection.focused_terminal() {
                    modals.clear_terminal_scroll(terminal, &projection);
                    writers
                        .service_requests
                        .write(ServiceRequest(ClientMessage::EnterCopyMode {
                            process_id: pid,
                        }));
                }
            }
            [b']'] => {
                command_invocations
                    .write(CommandInvocation::new(Entity::PLACEHOLDER, "paste_buffer"));
                display.full_clear = true;
            }
            [b'='] | [b'#'] => buffer_picker.open(&mut modals, &mut display),
            _ => {}
        }
    } else if !projection.focused_terminal_copy_mode() {
        let mut pty = state.decoded.pty_bytes(&state.slice);
        writers.flush_pty(&mut pty, &projection, &mut modals);
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_events(
    mut tracker: ResMut<CommandTracker>,
    mut buffer_picker_events: MessageReader<BufferPickerOpenRequested>,
    mut windows: Query<&mut TuiDisplay, With<PrimaryWindow>>,
    unavailable: Query<&ServiceUnavailable>,
    projection: LayoutProjection,
    layout_settings: Res<LayoutSettings>,
    appearance: Res<AppearanceSettings>,
    schemes: Query<Ref<ResolvedColorScheme>>,
    mut modals: TuiModals,
    mut power_spawner: PowerModalSpawner,
    mut buffer_picker: TuiBufferPicker,
) {
    let Ok(mut display) = windows.single_mut() else {
        return;
    };
    if buffer_picker_events.read().count() > 0 {
        buffer_picker.open(&mut modals, &mut display);
    }
    if layout_settings.is_changed() {
        display.focus_follows_mouse = layout_settings.pane.focus_follows_mouse;
    }
    if let Some(scheme) = schemes.iter().next()
        && (scheme.is_changed() || appearance.is_changed())
    {
        let is_light = scheme.0 == ResolvedScheme::Light;
        if display.theme.is_light() != is_light && !display.explicit_theme {
            display.theme = display.theme.for_scheme(is_light);
            display.full_clear = true;
        }
    }
    if let Some(reason) = unavailable.iter().next() {
        display.exit = Some(Err(reason.0.clone()));
        return;
    }
    if tracker.choose_tree_requested {
        tracker.choose_tree_requested = false;
        power_spawner.open_tree_picker(&mut display);
    }
    if tracker.find_window_requested {
        tracker.find_window_requested = false;
        let query = tracker.find_window_query.take();
        power_spawner.open_find_window(query, &mut display);
    }
    if let Some((tab, current_name)) = tracker.rename_tab_requested.take() {
        power_spawner.open_rename_tab(tab, current_name, &mut display);
    }
    if tracker.space_picker_requested {
        tracker.space_picker_requested = false;
        let ui = projection.layout_ui().unwrap_or_default();
        let active = ui
            .spaces
            .spaces
            .iter()
            .position(|space| space.is_active)
            .unwrap_or(0);
        modals.open_space_picker(active, &mut display);
    }
    if tracker.settings_requested {
        tracker.settings_requested = false;
        modals.open_settings(&mut display);
    }
    if tracker.exit_requested {
        display.exit = Some(Ok(()));
        return;
    }
    if projection.pane_count() > 0 {
        display.seen_pane = true;
    }
}
