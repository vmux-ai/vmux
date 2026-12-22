use bevy::input::{InputSystems, mouse::MouseButtonInput};
use bevy::prelude::*;
use bevy::window::{CursorMoved, WindowFocused};
#[cfg(target_os = "macos")]
use bevy::winit::WINIT_WINDOWS;
#[cfg(target_os = "macos")]
use inbox::PointerOrigin;
#[cfg(target_os = "macos")]
use objc2_app_kit::NSView;
#[cfg(target_os = "macos")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use inbox::PointerInboxQuery;
pub use inbox::{PointerInbox, PointerInboxPort};
pub use state::{
    PointerCapture, PointerCaptureMut, PointerCaptureRef, PointerInput, PointerState,
    PointerStateMut, PointerUpdated, WindowGesture,
};

mod inbox;
mod state;
#[cfg(test)]
mod tests;

pub struct PointerPlugin;

impl Plugin for PointerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PointerInbox>()
            .add_message::<PointerInput>()
            .add_message::<PointerUpdated>()
            .configure_sets(
                PreUpdate,
                (PointerSet::Receive, PointerSet::Apply, PointerSet::Route).chain(),
            )
            .add_systems(
                PreUpdate,
                (
                    initialize,
                    ApplyDeferred,
                    receive,
                    translate,
                    translate_focus,
                )
                    .chain()
                    .after(InputSystems)
                    .in_set(PointerSet::Receive),
            )
            .add_systems(PreUpdate, apply.in_set(PointerSet::Apply))
            .add_systems(PostUpdate, publish.in_set(PointerSet::Publish));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerSet {
    Receive,
    Apply,
    Route,
    Publish,
}

fn initialize(
    windows: Query<Entity, (With<Window>, Without<PointerState>)>,
    mut commands: Commands,
) {
    for entity in &windows {
        commands.entity(entity).insert((
            PointerState::default(),
            PointerCapture::default(),
            WindowGesture::default(),
        ));
    }
}

fn receive(
    inbox: Res<PointerInbox>,
    mut windows: Query<(Entity, &mut PointerCapture), With<PointerState>>,
    mut writer: MessageWriter<PointerInput>,
) {
    for (_, mut capture) in &mut windows {
        capture.consumed.clear();
        capture.suppressed.clear();
        capture.routed.clear();
    }
    let mut mailbox = inbox.0.lock().unwrap_or_else(|error| error.into_inner());
    if std::mem::take(&mut mailbox.reset) {
        for (window, _) in &windows {
            writer.write(PointerInput::cancel(window));
        }
    }
    for input in mailbox.pending.drain(..) {
        writer.write(input);
    }
}

fn translate(
    mut cursors: MessageReader<CursorMoved>,
    mut buttons: MessageReader<MouseButtonInput>,
    windows: Query<(Entity, &Window, &PointerState)>,
    inbox: Res<PointerInbox>,
    mut writer: MessageWriter<PointerInput>,
) {
    let mut samples = Vec::<PointerInput>::new();
    for event in cursors.read() {
        if inbox.uses_native(event.window) {
            continue;
        }
        let Ok((_, window, pointer)) = windows.get(event.window) else {
            continue;
        };
        samples.push(PointerInput::sample(
            event.window,
            event.position * window.resolution.scale_factor(),
            pointer.buttons,
            true,
        ));
    }
    for event in buttons.read() {
        if inbox.uses_native(event.window) {
            continue;
        }
        let Ok((_, window, pointer)) = windows.get(event.window) else {
            continue;
        };
        let mut input = match samples
            .iter()
            .rev()
            .find(|input| input.window == event.window)
        {
            Some(input) => *input,
            None => PointerInput {
                native_token: 0,
                window: event.window,
                position_px: window.physical_cursor_position().or(pointer.position_px),
                buttons: pointer.buttons,
                motion: false,
                cancelled: false,
                modifiers: None,
            },
        };
        let pressed = event.state.is_pressed();
        match event.button {
            MouseButton::Left => input.buttons.left = pressed,
            MouseButton::Right => input.buttons.right = pressed,
            MouseButton::Middle => input.buttons.middle = pressed,
            _ => continue,
        }
        input.motion = false;
        samples.push(input);
    }
    for (entity, window, pointer) in &windows {
        if inbox.uses_native(entity) || samples.iter().any(|sample| sample.window == entity) {
            continue;
        }
        if let Some(position) = window.physical_cursor_position()
            && pointer.position_px != Some(position)
        {
            samples.push(PointerInput::sample(
                entity,
                position,
                pointer.buttons,
                true,
            ));
        }
    }
    for input in samples {
        writer.write(input);
    }
}

fn translate_focus(
    mut focus: MessageReader<WindowFocused>,
    mut writer: MessageWriter<PointerInput>,
) {
    for event in focus.read() {
        if !event.focused {
            writer.write(PointerInput::cancel(event.window));
        }
    }
}

fn apply(
    mut inputs: MessageReader<PointerInput>,
    mut windows: Query<(&mut PointerState, &mut PointerCapture), With<Window>>,
    entities: Query<()>,
    mut updated: MessageWriter<PointerUpdated>,
) {
    for input in inputs.read() {
        if input
            .position_px
            .is_some_and(|position| !position.is_finite())
        {
            continue;
        }
        let Ok((mut pointer, mut capture)) = windows.get_mut(input.window) else {
            continue;
        };
        let mut capture = PointerCaptureMut(&mut capture);
        let capture_owner = capture.owner();
        if input.cancelled {
            capture.clear();
        }
        let mut event = PointerStateMut(&mut pointer).update(*input);
        event.capture_owner = capture_owner;
        updated.write(event);
    }
    for (_, mut capture) in &mut windows {
        let mut capture = PointerCaptureMut(&mut capture);
        if capture
            .owner()
            .is_some_and(|owner| !entities.contains(owner))
        {
            capture.clear();
        }
    }
}

fn publish(inbox: Res<PointerInbox>, windows: Query<(Entity, &Window, &PointerState)>) {
    #[allow(unused_mut)]
    let mut origins = Vec::new();
    #[cfg(target_os = "macos")]
    WINIT_WINDOWS.with_borrow(|native| {
        for (entity, _, pointer) in &windows {
            let Some(window) = native.get_window(entity) else {
                continue;
            };
            let Ok(handle) = window.window_handle() else {
                continue;
            };
            let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                continue;
            };
            let view: &NSView = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
            let Some(window) = view.window() else {
                continue;
            };
            origins.push(PointerOrigin::from_pointer(
                entity,
                (&*window as *const objc2_app_kit::NSWindow) as isize,
                pointer,
            ));
        }
    });
    #[cfg(not(target_os = "macos"))]
    let _ = windows;
    inbox
        .0
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .origins = origins;
}
