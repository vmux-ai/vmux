use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use vmux_api::protocol::ClientMessage;
use vmux_command::{CommandInvocation, ReadCommandRequests};
use vmux_ecs::service::{ServiceRequest, ServiceUnavailable};
use vmux_layout::SelectRequest;
use vmux_layout::settings::LayoutSettings;
use vmux_setting::{AppearanceSettings, ResolvedColorScheme, ResolvedScheme, SettingsSaveRequest};
use vmux_shortcut::PendingPrefix;
use vmux_space::SpaceConfig;

use crate::driver::terminal::{TerminalDriver, TerminalDriverMut};
use crate::input::{CopyModeInput, CsiInput, DecodedKey, MouseEvent, PowerModalInput};
use crate::navigator::NavigatorMode;
use crate::render::HitMap;
use crate::theme::ThemeStore;
use crate::world::{BootConfig, CommandTracker, LayoutProjection, PowerOverlayState};

use super::SessionSet;
use super::types::{
    PaneResizeDrag, PaneWeightResize, PendingKey, PowerModalSpawner, SidebarResizeDrag, TuiDisplay,
    TuiInputQueue, TuiModals, TuiPendingKey,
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
    service_requests: MessageWriter<'w, ServiceRequest>,
    select_requests: MessageWriter<'w, SelectRequest>,
    pane_resizes: MessageWriter<'w, PaneWeightResize>,
    command_invocations: MessageWriter<'w, CommandInvocation>,
    settings_saves: MessageWriter<'w, SettingsSaveRequest>,
    power: PowerOverlayState<'w, 's>,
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
        if self.power.is_synchronized() {
            let targets = self.power.live_terminals();
            if !targets.is_empty() {
                for (terminal, pid) in targets {
                    modals.clear_terminal_scroll(terminal, projection);
                    self.service_requests
                        .write(ServiceRequest(ClientMessage::ProcessInput {
                            process_id: pid,
                            data: data.clone(),
                        }));
                }
                return;
            }
        }
        if let Some((terminal, pid)) = projection.focused_terminal() {
            modals.clear_terminal_scroll(terminal, projection);
            self.service_requests
                .write(ServiceRequest(ClientMessage::ProcessInput {
                    process_id: pid,
                    data,
                }));
        }
    }

    fn copy_mode_key(&mut self, bytes: &[u8], projection: &LayoutProjection) -> Option<usize> {
        let (key, consumed) = CopyModeInput(bytes).parse()?;
        if let Some((_, pid)) = projection.focused_terminal() {
            self.service_requests
                .write(ServiceRequest(ClientMessage::CopyModeKey {
                    process_id: pid,
                    key,
                }));
        }
        Some(consumed)
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue_pending_key(
        &mut self,
        window: Entity,
        decoded: DecodedKey,
        slice: &[u8],
        was_pending: bool,
        was_repeating: bool,
        pty_batch: &mut Vec<u8>,
        projection: &LayoutProjection,
        modals: &mut TuiModals,
        tracker: &mut CommandTracker,
        pending: &mut TuiPendingKey,
    ) {
        self.flush_pty(pty_batch, projection, modals);
        tracker.dispatched = false;
        self.keyboard
            .write_batch(decoded.keyboard_events(ButtonState::Pressed, window));
        pending.0 = Some(PendingKey {
            decoded,
            slice: slice.to_vec(),
            was_pending,
            was_repeating,
            released: false,
        });
    }

    fn fallback_step(rest: &[u8], in_copy_mode: bool, pty_batch: &mut Vec<u8>) -> usize {
        let step = CsiInput(rest).csi_len().unwrap_or_else(|| {
            if rest.len() >= 3 && rest[0] == 0x1b && rest[1] == b'O' {
                3
            } else {
                1
            }
        });
        if !in_copy_mode {
            pty_batch.extend_from_slice(&rest[..step]);
        }
        step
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
    ),
    With<PrimaryWindow>,
>;

#[allow(clippy::too_many_arguments)]
fn process_queued(
    mut windows: InputWindow,
    mut driver: Option<ResMut<TerminalDriver>>,
    boot: Res<BootConfig>,
    layout_settings: Res<LayoutSettings>,
    mut space_config: ResMut<SpaceConfig>,
    projection: LayoutProjection,
    mut tracker: ResMut<CommandTracker>,
    prefixes: Query<&PendingPrefix>,
    mut writers: TuiInputWriters,
    mut modals: TuiModals,
    mut power_modals: PowerModalInput,
) {
    let Ok((window, mut display, mut queue, mut pending, hits, mut sidebar_drag, mut pane_drag)) =
        windows.single_mut()
    else {
        return;
    };
    if pending.0.is_some() {
        return;
    }
    if let Some((bytes, flush)) = queue.chunks.pop_front() {
        let was_pending = prefixes.iter().any(|prefix| prefix.accepted.is_some());
        let was_repeating = prefixes
            .iter()
            .any(|prefix| prefix.accepted.is_some() && prefix.repeating);
        let in_copy_mode = !was_pending && projection.focused_terminal_copy_mode();
        let (mut pty_batch, mut idx) = (Vec::new(), 0usize);
        while idx < bytes.len() {
            if super::types::TuiModalCloseFlush(&mut display)
                .requeue_tail(&mut queue, &bytes, idx, flush)
            {
                break;
            }
            let rest = &bytes[idx..];
            if !flush
                && (CsiInput(rest).is_incomplete_escape()
                    || crate::input::RawKeyInput(rest).is_incomplete_utf8())
            {
                if let Some(driver) = driver.as_mut() {
                    TerminalDriverMut(driver).retain_tail(rest);
                }
                break;
            }
            if let Some(mouse) = MouseEvent::parse(rest) {
                modals.handle_mouse(
                    &mouse,
                    &mut display,
                    hits,
                    &mut sidebar_drag,
                    &mut pane_drag,
                    &boot,
                    &layout_settings,
                    &projection,
                    &mut writers.select_requests,
                    &mut writers.service_requests,
                    &mut writers.pane_resizes,
                );
                idx += mouse.consumed;
                continue;
            }
            if let Some(consumed) = power_modals.handle(rest, &mut display) {
                idx += consumed;
                continue;
            }
            if let Some(consumed) = modals.handle_modal_key(
                rest,
                &mut display,
                &boot,
                &projection,
                &mut space_config,
                &mut writers.settings_saves,
                &mut writers.command_invocations,
                &mut writers.service_requests,
            ) {
                idx += consumed;
                continue;
            }
            if in_copy_mode && let Some(consumed) = writers.copy_mode_key(rest, &projection) {
                idx += consumed;
                continue;
            }
            if let Some(decoded) = DecodedKey::parse(rest) {
                let slice = &rest[..decoded.consumed];
                if was_pending || decoded.ctrl || decoded.alt || decoded.super_key {
                    idx += decoded.consumed;
                    writers.enqueue_pending_key(
                        window,
                        decoded,
                        slice,
                        was_pending,
                        was_repeating,
                        &mut pty_batch,
                        &projection,
                        &mut modals,
                        &mut tracker,
                        &mut pending,
                    );
                    if idx < bytes.len() {
                        queue.chunks.push_front((bytes[idx..].to_vec(), flush));
                    }
                    break;
                }
                if !in_copy_mode {
                    pty_batch.extend_from_slice(&decoded.pty_bytes(slice));
                }
                idx += decoded.consumed;
                continue;
            }
            idx += TuiInputWriters::fallback_step(rest, in_copy_mode, &mut pty_batch);
        }
        display.modal_closed = false;
        writers.flush_pty(&mut pty_batch, &projection, &mut modals);
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_pending_key(
    mut windows: Query<(Entity, &mut TuiDisplay, &mut TuiPendingKey), With<PrimaryWindow>>,
    tracker: Res<CommandTracker>,
    prefixes: Query<&PendingPrefix>,
    mut keyboard: ResMut<Messages<KeyboardInput>>,
    boot: Res<BootConfig>,
    mut layout_settings: ResMut<LayoutSettings>,
    projection: LayoutProjection,
    power: PowerOverlayState,
    mut modals: TuiModals,
    mut command_invocations: MessageWriter<CommandInvocation>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let Ok((window, mut display, mut pending)) = windows.single_mut() else {
        return;
    };
    let Some(state) = pending.0.as_mut() else {
        return;
    };
    if !state.released {
        keyboard.write_batch(state.decoded.keyboard_events(ButtonState::Released, window));
        state.released = true;
        return;
    }
    let state = pending.0.take().unwrap();
    let now_pending = prefixes.iter().any(|prefix| prefix.accepted.is_some());
    let cancelled_with_escape = state.was_pending
        && !now_pending
        && state.decoded.key == KeyCode::Escape
        && !state.decoded.ctrl
        && !state.decoded.alt
        && !state.decoded.super_key;
    if tracker.dispatched || now_pending || cancelled_with_escape {
        display.full_clear = true;
    } else if state.was_pending
        && !state.was_repeating
        && !state.decoded.ctrl
        && !state.decoded.alt
        && !state.decoded.super_key
    {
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
                let next = if layout_settings.pane.gap > 0.0 {
                    0.0
                } else {
                    8.0
                };
                layout_settings.pane.gap = next;
                display.full_clear = true;
            }
            [b't'] => {
                display.theme = display.theme.next();
                display.explicit_theme = true;
                let _ = ThemeStore::save(display.theme);
                display.full_clear = true;
            }
            [b':'] => modals.open_command_prompt(&mut display),
            [b'['] => {
                if let Some((terminal, pid)) = projection.focused_terminal() {
                    modals.clear_terminal_scroll(terminal, &projection);
                    service_requests.write(ServiceRequest(ClientMessage::EnterCopyMode {
                        process_id: pid,
                    }));
                }
            }
            _ => {}
        }
    } else if !projection.focused_terminal_copy_mode() {
        let pty = state.decoded.pty_bytes(&state.slice);
        if !pty.is_empty() {
            let targets = if power.is_synchronized() {
                power.live_terminals()
            } else {
                projection.focused_terminal().into_iter().collect()
            };
            for (terminal, pid) in targets {
                modals.clear_terminal_scroll(terminal, &projection);
                service_requests.write(ServiceRequest(ClientMessage::ProcessInput {
                    process_id: pid,
                    data: pty.clone(),
                }));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_events(
    mut tracker: ResMut<CommandTracker>,
    mut windows: Query<&mut TuiDisplay, With<PrimaryWindow>>,
    unavailable: Query<&ServiceUnavailable>,
    projection: LayoutProjection,
    layout_settings: Res<LayoutSettings>,
    appearance: Res<AppearanceSettings>,
    schemes: Query<Ref<ResolvedColorScheme>>,
    mut modals: TuiModals,
    mut power_spawner: PowerModalSpawner,
) {
    let Ok(mut display) = windows.single_mut() else {
        return;
    };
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
