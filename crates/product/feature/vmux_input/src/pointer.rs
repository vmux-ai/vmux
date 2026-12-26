use bevy::input::{InputSystems, mouse::MouseButtonInput};
use bevy::prelude::*;
use bevy::window::{CursorMoved, WindowFocused};
use inbox::PointerOrigin;

pub use vmux_ecs::PointerSet;

use crate::platform::{Host, InputPlatform};

pub use inbox::{PointerInbox, PointerMailbox};
pub use state::{
    PointerButtons, PointerCapture, PointerClaim, PointerInput, PointerState, PointerTransition,
    PointerUpdated, WindowGesture,
};

mod inbox;
mod state;
#[cfg(test)]
mod tests;

pub struct PointerPlugin;

impl Plugin for PointerPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerInput>()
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
        let world = app.world_mut();
        if world.query::<&PointerInbox>().iter(world).next().is_none() {
            world.spawn((Name::new("Pointer inbox"), PointerInbox::default()));
        }
    }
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
    inboxes: Query<&PointerInbox>,
    mut windows: Query<(Entity, &mut PointerCapture), With<PointerState>>,
    mut writer: MessageWriter<PointerInput>,
) {
    let Ok(inbox) = inboxes.single() else {
        return;
    };
    for (_, mut capture) in &mut windows {
        capture.consumed.clear();
        capture.suppressed.clear();
        capture.routed.clear();
    }
    let mut mailbox = inbox.0.0.lock().unwrap_or_else(|error| error.into_inner());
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
    inboxes: Query<&PointerInbox>,
    mut writer: MessageWriter<PointerInput>,
) {
    let Ok(inbox) = inboxes.single() else {
        return;
    };
    let mut samples = Vec::<PointerInput>::new();
    for event in cursors.read() {
        if inbox.0.uses_native(event.window) {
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
        if inbox.0.uses_native(event.window) {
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
        if inbox.0.uses_native(entity) || samples.iter().any(|sample| sample.window == entity) {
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
        let capture_owner = capture.claim.owner;
        if input.cancelled {
            capture.claim.clear();
        }
        let transition = PointerTransition::from((*pointer, *input));
        *pointer = transition.state;
        let mut event = transition.updated;
        event.capture_owner = capture_owner;
        updated.write(event);
    }
    for (_, mut capture) in &mut windows {
        if capture
            .claim
            .owner
            .is_some_and(|owner| !entities.contains(owner))
        {
            capture.claim.clear();
        }
    }
}

fn publish(inboxes: Query<&PointerInbox>, windows: Query<(Entity, &Window, &PointerState)>) {
    let Ok(inbox) = inboxes.single() else {
        return;
    };
    let mut origins = Vec::new();
    for (entity, native_window) in Host::native_windows(&windows) {
        if let Ok((_, _, pointer)) = windows.get(entity) {
            origins.push(PointerOrigin::from_pointer(entity, native_window, pointer));
        }
    }
    inbox
        .0
        .0
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .origins = origins;
}
