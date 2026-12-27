use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::prelude::*;
use bevy_window::prelude::*;
use vmux_contract::layout::window::FocusedWindow;

use super::super::linux_codec::{LinuxFocusDecision, LinuxFocusSnapshot, LinuxFocusTransition};
use crate::PopupWebview;
use crate::host_focus::{HostFocusIntent, HostFocusTarget};
use crate::popup::PopupPresented;

pub(crate) struct HostFocusPlatformPlugin;

impl Plugin for HostFocusPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Last, (initialize, apply_winit).chain());
    }
}

#[derive(Component, Default)]
struct LinuxFocusHandoff {
    pending: bool,
}

fn initialize(
    windows: Populated<Entity, (With<Window>, Without<LinuxFocusHandoff>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands.entity(window).insert(LinuxFocusHandoff::default());
    }
}

fn apply_winit(
    intent: Single<&HostFocusIntent>,
    focused_window: FocusedWindow,
    active_popups: Query<(), (With<PopupWebview>, With<PopupPresented>)>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut windows: Populated<(Entity, &mut LinuxFocusHandoff), With<Window>>,
) {
    let popup_active = !active_popups.is_empty();
    for (window, mut handoff) in &mut windows {
        let decision = LinuxFocusDecision::from(LinuxFocusSnapshot {
            window_focused: Some(window) == focused_window.entity(),
            popup_active,
            winit_intent: intent.kind == HostFocusTarget::WinitHost,
        });
        let transition = LinuxFocusTransition::from((handoff.pending, decision));
        handoff.pending = transition.next_pending;
        if transition.release_keys {
            keys.release_all();
        }
    }
}
