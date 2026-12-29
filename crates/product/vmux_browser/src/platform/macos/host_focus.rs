use core::ptr;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use bevy_input::prelude::*;
use bevy_window::prelude::*;
use bevy_winit::WINIT_WINDOWS;
use objc2_app_kit::{NSResponder, NSView};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_contract::layout::window::FocusedWindow;

use crate::host_focus::{HostFocusIntent, HostFocusTarget};

pub(crate) struct HostFocusPlatformPlugin;

impl Plugin for HostFocusPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Last, (initialize, apply_winit).chain());
    }
}

fn initialize(
    windows: Populated<Entity, (With<Window>, Without<KeyWindowHandoff>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands.entity(window).insert(KeyWindowHandoff::default());
    }
}

fn apply_winit(
    _non_send: NonSendMarker,
    intent: Single<&HostFocusIntent>,
    focused_window: FocusedWindow,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut windows: Populated<(Entity, &mut KeyWindowHandoff), With<Window>>,
) {
    for (window, mut handoff) in &mut windows {
        if intent.kind != HostFocusTarget::WinitHost || Some(window) != focused_window.entity() {
            handoff.0 = false;
            continue;
        }
        if ReclaimOutcome::request(window).releases(&mut handoff.0) {
            keys.release_all();
        }
    }
}

#[derive(Component, Default)]
struct KeyWindowHandoff(bool);

enum ReclaimOutcome {
    AlreadyWinit,
    Reclaimed,
    PendingKeyWindow,
    Failed,
    NoView,
}

impl ReclaimOutcome {
    fn releases(self, pending: &mut bool) -> bool {
        match self {
            Self::Reclaimed => {
                *pending = false;
                true
            }
            Self::PendingKeyWindow => {
                *pending = true;
                false
            }
            Self::AlreadyWinit if *pending => {
                *pending = false;
                true
            }
            Self::AlreadyWinit | Self::Failed | Self::NoView => false,
        }
    }

    fn request(window_entity: Entity) -> Self {
        let view_ptr = WINIT_WINDOWS.with_borrow(|windows| {
            let id = windows.entity_to_winit.get(&window_entity)?;
            let wrapper = windows.windows.get(id)?;
            let handle = wrapper.window_handle().ok()?;
            match handle.as_raw() {
                RawWindowHandle::AppKit(h) => Some(h.ns_view.as_ptr()),
                _ => None,
            }
        });
        let Some(view_ptr) = view_ptr else {
            return Self::NoView;
        };
        let view: &NSView = unsafe { &*view_ptr.cast::<NSView>() };
        let Some(window) = view.window() else {
            return Self::NoView;
        };
        let responder: &NSResponder = view;
        let already_winit = window.firstResponder().is_some_and(|current| {
            ptr::eq(
                (&*current) as *const NSResponder,
                responder as *const NSResponder,
            )
        });
        let changed_responder = !already_winit;
        if changed_responder && !window.makeFirstResponder(Some(responder)) {
            return Self::Failed;
        }
        if !window.isKeyWindow() {
            if changed_responder {
                return Self::PendingKeyWindow;
            }
            return Self::Failed;
        }
        if already_winit {
            Self::AlreadyWinit
        } else {
            Self::Reclaimed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_key_window_releases_keys_when_winit_becomes_responder() {
        let mut handoff = KeyWindowHandoff::default();
        assert!(!ReclaimOutcome::PendingKeyWindow.releases(&mut handoff.0));
        assert!(ReclaimOutcome::AlreadyWinit.releases(&mut handoff.0));
        assert!(!ReclaimOutcome::AlreadyWinit.releases(&mut handoff.0));
    }
}
