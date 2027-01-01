use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::ButtonState;
use bevy_input::keyboard::{Key, KeyboardInput, NativeKey};
use bevy_input::prelude::*;
use bevy_window::PrimaryWindow;
use vmux_api::protocol::ClientMessage;
use vmux_command::{CommandInvocation, ReadCommandRequests};
use vmux_setting::{AppearanceSettings, ResolvedColorScheme, ResolvedScheme};
use vmux_shell::settings::LayoutSettings;
use vmux_shortcut::PendingPrefix;
use vmux_terminal::BufferPickerOpenRequested;
use vmux_transport::{ServiceRequest, ServiceUnavailable};

use crate::input::TuiBufferPicker;
use crate::navigator::{FileNavigator, NavigatorMode};
use crate::settings::SettingsModal;
use crate::theme::{ThemePreset, ThemeStore};
use crate::world::{BootConfig, CommandTracker, LayoutProjection, PowerOverlayState};

use super::types::{
    CommandPromptHistory, CommandPromptModal, FindWindowModal, RenameTabModal, SpacePickerModal,
    TreePickerModal, TuiDisplay, TuiModals, TuiPendingKey,
};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SessionSyncSet {
    PendingKey,
    Display,
    Requests,
}

#[derive(Message, Clone, Copy)]
struct LeaderKeyFallback(u8);

pub(super) struct TuiSessionSyncPlugin;

impl Plugin for TuiSessionSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<LeaderKeyFallback>()
            .configure_sets(
                Update,
                (
                    SessionSyncSet::PendingKey,
                    SessionSyncSet::Display,
                    SessionSyncSet::Requests,
                )
                    .chain()
                    .after(ReadCommandRequests),
            )
            .add_systems(
                Update,
                (
                    (
                        resolve_pending_key,
                        apply_leader_key_display,
                        apply_leader_key_modals,
                        release_pending_key,
                    )
                        .chain()
                        .in_set(SessionSyncSet::PendingKey),
                    (
                        open_buffer_picker,
                        apply_display_settings,
                        check_unavailable,
                    )
                        .chain()
                        .in_set(SessionSyncSet::Display),
                    apply_tracker_requests.in_set(SessionSyncSet::Requests),
                ),
            );
    }
}

fn resolve_pending_key(
    mut windows: Query<(&mut TuiDisplay, &mut TuiPendingKey), With<PrimaryWindow>>,
    state_q: Query<(Option<&PendingPrefix>, Option<&CommandTracker>)>,
    projection: LayoutProjection,
    power: PowerOverlayState,
    mut modals: TuiModals,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut leader_keys: MessageWriter<LeaderKeyFallback>,
) {
    let Ok((mut display, mut pending)) = windows.single_mut() else {
        return;
    };
    let Some(state) = pending.0.take_if(|state| state.released) else {
        return;
    };
    let now_pending = state_q
        .iter()
        .filter_map(|(p, _)| p)
        .any(|prefix| prefix.accepted.is_some());
    let bare = !state.decoded.ctrl && !state.decoded.alt && !state.decoded.super_key;
    let cancelled_with_escape =
        state.was_pending && !now_pending && bare && state.decoded.key == KeyCode::Escape;
    let dispatched = state_q
        .iter()
        .find_map(|(_, t)| t)
        .is_some_and(|tracker| tracker.dispatched);
    if dispatched || now_pending || cancelled_with_escape {
        display.full_clear = true;
    } else if state.was_pending && !state.was_repeating && bare {
        let pty = Option::<Vec<u8>>::from(state.decoded);
        if let [byte] = pty.as_deref().unwrap_or(&state.slice) {
            leader_keys.write(LeaderKeyFallback(*byte));
        }
    } else if !projection.focused_terminal_copy_mode() {
        let data = Option::<Vec<u8>>::from(state.decoded).unwrap_or(state.slice);
        if !data.is_empty() {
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
}

fn apply_leader_key_display(
    mut leader_keys: MessageReader<LeaderKeyFallback>,
    mut windows: Query<&mut TuiDisplay, With<PrimaryWindow>>,
    mut layout_settings: Query<&mut LayoutSettings>,
    mut command_invocations: MessageWriter<CommandInvocation>,
) {
    let Ok(mut display) = windows.single_mut() else {
        return;
    };
    for LeaderKeyFallback(byte) in leader_keys.read().copied() {
        match byte {
            b'd' => display.exit = Some(Ok(())),
            b'b' => {
                command_invocations.write(CommandInvocation::from((
                    Entity::PLACEHOLDER,
                    "toggle_layout",
                )));
                display.full_clear = true;
            }
            b'u' => {
                display.bar_position = !display.bar_position;
                let _ = <()>::try_from(ThemeStore::from(display.bar_position));
                display.full_clear = true;
            }
            b'g' => {
                if let Ok(mut settings) = layout_settings.single_mut() {
                    settings.pane.gap = if settings.pane.gap > 0.0 { 0.0 } else { 8.0 };
                }
                display.full_clear = true;
            }
            b't' => {
                display.theme = display.theme + 1;
                display.explicit_theme = true;
                let _ = <()>::try_from(ThemeStore::from(display.theme));
                display.full_clear = true;
            }
            b']' => {
                command_invocations.write(CommandInvocation::from((
                    Entity::PLACEHOLDER,
                    "paste_buffer",
                )));
                display.full_clear = true;
            }
            _ => {}
        }
    }
}

fn apply_leader_key_modals(
    mut leader_keys: MessageReader<LeaderKeyFallback>,
    mut windows: Query<&mut TuiDisplay, With<PrimaryWindow>>,
    projection: LayoutProjection,
    mut modals: TuiModals,
    mut buffer_picker: TuiBufferPicker,
    boot: Query<&BootConfig>,
    prompt_history: Query<&CommandPromptHistory>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let Ok(mut display) = windows.single_mut() else {
        return;
    };
    for LeaderKeyFallback(byte) in leader_keys.read().copied() {
        match byte {
            b',' => modals.open_settings(&mut display),
            b'e' => {
                if let Ok(boot) = boot.single() {
                    let dir = projection.active_project_dir(&boot.cwd);
                    modals.open_navigator(dir, NavigatorMode::Explore, &mut display);
                }
            }
            b':' => {
                buffer_picker.close_all();
                let history = prompt_history
                    .single()
                    .map(|history| history.entries.as_slice())
                    .unwrap_or(&[]);
                modals.open_command_prompt(history, &mut display);
            }
            b'[' => {
                if let Some((terminal, pid)) = projection.focused_terminal() {
                    modals.clear_terminal_scroll(terminal, &projection);
                    service_requests.write(ServiceRequest(ClientMessage::EnterCopyMode {
                        process_id: pid,
                    }));
                }
            }
            b'=' | b'#' => buffer_picker.open(&mut modals, &mut display),
            _ => {}
        }
    }
}

fn release_pending_key(
    mut windows: Query<(Entity, &mut TuiPendingKey), With<PrimaryWindow>>,
    mut keyboard: ResMut<Messages<KeyboardInput>>,
) {
    let Ok((window, mut pending)) = windows.single_mut() else {
        return;
    };
    let Some(state) = pending.0.as_mut() else {
        return;
    };
    if !state.released {
        keyboard.write_batch(Vec::<KeyCode>::from(state.decoded).into_iter().rev().map(
            |key_code| KeyboardInput {
                key_code,
                logical_key: Key::Unidentified(NativeKey::Unidentified),
                state: ButtonState::Released,
                text: None,
                repeat: false,
                window,
            },
        ));
        state.released = true;
    }
}

fn open_buffer_picker(
    mut buffer_picker_events: MessageReader<BufferPickerOpenRequested>,
    mut windows: Query<&mut TuiDisplay, With<PrimaryWindow>>,
    mut modals: TuiModals,
    mut buffer_picker: TuiBufferPicker,
) {
    let Ok(mut display) = windows.single_mut() else {
        return;
    };
    if buffer_picker_events.read().count() > 0 {
        buffer_picker.open(&mut modals, &mut display);
    }
}

fn apply_display_settings(
    mut windows: Query<&mut TuiDisplay, With<PrimaryWindow>>,
    layout_settings: Query<Ref<LayoutSettings>>,
    appearance: Query<Ref<AppearanceSettings>>,
    schemes: Query<Ref<ResolvedColorScheme>>,
) {
    let Ok(mut display) = windows.single_mut() else {
        return;
    };
    if let Ok(layout_settings) = layout_settings.single()
        && layout_settings.is_changed()
    {
        display.focus_follows_mouse = layout_settings.pane.focus_follows_mouse;
    }
    let appearance_changed = appearance.single().is_ok_and(|a| a.is_changed());
    if let Some(scheme) = schemes.iter().next()
        && (scheme.is_changed() || appearance_changed)
    {
        let is_light = scheme.0 == ResolvedScheme::Light;
        if bool::from(display.theme) != is_light && !display.explicit_theme {
            display.theme = ThemePreset::from((display.theme, is_light));
            display.full_clear = true;
        }
    }
}

fn check_unavailable(
    mut windows: Query<&mut TuiDisplay, With<PrimaryWindow>>,
    unavailable: Query<&ServiceUnavailable>,
) {
    let Ok(mut display) = windows.single_mut() else {
        return;
    };
    if let Some(reason) = unavailable.iter().next() {
        display.exit = Some(Err(reason.0.clone()));
    }
}

fn apply_tracker_requests(
    mut trackers: Query<&mut CommandTracker>,
    mut windows: Query<&mut TuiDisplay, With<PrimaryWindow>>,
    projection: LayoutProjection,
    mut modals: TuiModals,
    all_modals: Query<
        Entity,
        Or<(
            With<SpacePickerModal>,
            With<SettingsModal>,
            With<FileNavigator>,
            With<CommandPromptModal>,
            With<TreePickerModal>,
            With<FindWindowModal>,
            With<RenameTabModal>,
        )>,
    >,
) {
    let Ok(mut tracker) = trackers.single_mut() else {
        return;
    };
    let Ok(mut display) = windows.single_mut() else {
        return;
    };
    if display.exit.is_some() {
        return;
    }
    if tracker.choose_tree_requested {
        tracker.choose_tree_requested = false;
        for entity in &all_modals {
            modals.commands.entity(entity).try_despawn();
        }
        modals.commands.spawn(TreePickerModal::default());
        display.full_clear = true;
    }
    if tracker.find_window_requested {
        tracker.find_window_requested = false;
        let query = tracker.find_window_query.take();
        for entity in &all_modals {
            modals.commands.entity(entity).try_despawn();
        }
        modals.commands.spawn(FindWindowModal {
            query: query.unwrap_or_default(),
            selected: 0,
        });
        display.full_clear = true;
    }
    if let Some((tab, current_name)) = tracker.rename_tab_requested.take() {
        for entity in &all_modals {
            modals.commands.entity(entity).try_despawn();
        }
        modals.commands.spawn(RenameTabModal {
            tab,
            draft: current_name,
        });
        display.full_clear = true;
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
