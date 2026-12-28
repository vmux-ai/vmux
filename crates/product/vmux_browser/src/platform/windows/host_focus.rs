use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use bevy_input::prelude::*;
use bevy_window::prelude::*;
use vmux_contract::layout::window::FocusedWindow;

use super::super::win32_codec::{Win32FocusDecision, Win32FocusSnapshot, Win32FocusTransition};
use crate::PopupWebview;
use crate::host_focus::{HostFocusIntent, HostFocusTarget};
use crate::popup::PopupPresented;

use super::{GetActiveWindow, GetFocus, GetForegroundWindow, IsWindow, SetFocus};

pub(crate) struct HostFocusPlatformPlugin;

impl Plugin for HostFocusPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Last, (initialize, apply_winit).chain());
    }
}

#[derive(Component, Default)]
struct Win32FocusHandoff {
    pending: bool,
}

fn initialize(
    windows: Populated<Entity, (With<Window>, Without<Win32FocusHandoff>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands.entity(window).insert(Win32FocusHandoff::default());
    }
}

fn apply_winit(
    _non_send: NonSendMarker,
    intent: Single<&HostFocusIntent>,
    focused_window: FocusedWindow,
    active_popups: Query<(), (With<PopupWebview>, With<PopupPresented>)>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut windows: Populated<(Entity, &mut Win32FocusHandoff), With<Window>>,
) {
    let popup_active = !active_popups.is_empty();
    let host_hwnd = unsafe { GetActiveWindow() };
    let host_valid = !host_hwnd.is_null() && unsafe { IsWindow(host_hwnd) != 0 };
    let foreground_hwnd = unsafe { GetForegroundWindow() };
    let focused_hwnd = unsafe { GetFocus() };
    for (window, mut handoff) in &mut windows {
        if Some(window) != focused_window.entity() {
            handoff.pending = false;
            continue;
        }
        let snapshot = Win32FocusSnapshot {
            host_hwnd: host_hwnd as isize,
            foreground_hwnd: foreground_hwnd as isize,
            focused_hwnd: focused_hwnd as isize,
            host_valid,
            popup_active,
            winit_intent: intent.kind == HostFocusTarget::WinitHost,
        };
        let decision = Win32FocusDecision::from(snapshot);
        let transition = Win32FocusTransition::from((handoff.pending, decision));
        handoff.pending = transition.next_pending;
        if transition.call_set_focus && host_valid {
            unsafe {
                let _ = SetFocus(host_hwnd);
            }
        }
        if transition.release_keys {
            keys.release_all();
        }
    }
}
