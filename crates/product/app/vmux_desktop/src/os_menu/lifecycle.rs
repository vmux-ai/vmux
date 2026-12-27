use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use bevy_window::WindowCloseRequested;
use bevy_window::prelude::*;
use vmux_browser::OpenRequest;
use vmux_command::DispatchCommandInvocations;
use vmux_ecs::time::Clock;
use vmux_layout::stack::CloseRequest;
use vmux_layout::tab::TabClosed;
use vmux_window::menu::{Entry, MenuSet};

use super::{HideWindowsMenuEntry, OsMenuState};

pub(super) struct OsMenuLifecyclePlugin;

impl Plugin for OsMenuLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(remember_tab_close).add_systems(
            Update,
            (
                remember_stack_close_commands.after(DispatchCommandInvocations),
                remember_page_open.after(DispatchCommandInvocations),
                hide_window_on_close_request
                    .in_set(crate::window::CloseWindowSet)
                    .after(MenuSet::Dispatch)
                    .after(remember_stack_close_commands)
                    .after(remember_page_open),
                sync_close_item.after(hide_window_on_close_request),
            ),
        );
    }
}

fn sync_close_item(
    windows: Query<&Window, Without<vmux_contract::TuiWindow>>,
    mut state: Single<&mut OsMenuState>,
    mut close_entries: Query<&mut Entry, With<HideWindowsMenuEntry>>,
) {
    let any_visible = windows.iter().any(|w| w.visible);
    if state.close_item_enabled == any_visible {
        return;
    }
    state.close_item_enabled = any_visible;
    for mut entry in &mut close_entries {
        entry.enabled = any_visible;
    }
}

fn remember_stack_close_commands(
    mut reader: MessageReader<CloseRequest>,
    clock: Option<Res<Clock>>,
    mut state: Single<&mut OsMenuState>,
) {
    let real = Clock::real();
    let clock = clock.as_deref().unwrap_or(&real);
    for _ in reader.read() {
        state.last_stack_close_at = Some(clock.now());
    }
}

fn remember_tab_close(
    _trigger: On<TabClosed>,
    clock: Option<Res<Clock>>,
    mut state: Single<&mut OsMenuState>,
) {
    let real = Clock::real();
    let clock = clock.as_deref().unwrap_or(&real);
    state.last_tab_close_at = Some(clock.now());
}

fn remember_page_open(
    mut reader: MessageReader<OpenRequest>,
    clock: Option<Res<Clock>>,
    mut state: Single<&mut OsMenuState>,
) {
    let real = Clock::real();
    let clock = clock.as_deref().unwrap_or(&real);
    for request in reader.read() {
        if request
            .url
            .as_deref()
            .is_some_and(|url| url.starts_with("vmux://"))
        {
            state.last_hosted_page_open_at = Some(clock.now());
        }
    }
}

fn hide_window_on_close_request(
    mut closed: MessageReader<WindowCloseRequested>,
    mut windows: Query<&mut Window, Without<vmux_contract::TuiWindow>>,
    mut close_windows: MessageWriter<crate::window::CloseVmuxWindow>,
    mut hide_windows: MessageWriter<crate::runtime::HideAllWindowsRequest>,
    clock: Option<Res<Clock>>,
    state: Single<&OsMenuState>,
) {
    let real = Clock::real();
    let clock = clock.as_deref().unwrap_or(&real);
    let from_menu_key_equivalent = state
        .last_menu_command_at
        .is_some_and(|t| clock.elapsed_since(t) < OsMenuState::WINDOW_CLOSE_SUPPRESSION);
    let from_tab_close = state
        .last_tab_close_at
        .is_some_and(|t| clock.elapsed_since(t) < OsMenuState::WINDOW_CLOSE_SUPPRESSION);
    let from_stack_close = state
        .last_stack_close_at
        .is_some_and(|t| clock.elapsed_since(t) < OsMenuState::WINDOW_CLOSE_SUPPRESSION);
    let from_hosted_page_open = state
        .last_hosted_page_open_at
        .is_some_and(|t| clock.elapsed_since(t) < OsMenuState::HOSTED_PAGE_OPEN_SUPPRESSION);
    let window_count = windows.iter().count();
    for event in closed.read() {
        if from_menu_key_equivalent || from_stack_close || from_tab_close || from_hosted_page_open {
            info!(
                target: "vmux_desktop::window_close",
                window = ?event.window,
                from_menu_key_equivalent,
                from_stack_close,
                from_tab_close,
                from_hosted_page_open,
                "suppressed WindowCloseRequested"
            );
            continue;
        }
        if !windows.contains(event.window) {
            continue;
        }
        if window_count > 1 {
            close_windows.write(crate::window::CloseVmuxWindow(event.window));
            continue;
        }
        if let Ok(mut window) = windows.get_mut(event.window) {
            window.visible = false;
        }
        hide_windows.write(crate::runtime::HideAllWindowsRequest);
    }
}
