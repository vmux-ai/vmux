use crate::NativeKey;
use crate::NativeKeyInput;
use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;
use gestures::KeyboardGesturesPlugin;
use route::{KeyboardRoutePlugin, NativeChord};
use std::collections::HashSet;
use std::time::Instant;
use vmux_command::{KeyCombo, Keymap, Modifiers};

mod gestures;
mod route;
#[cfg(test)]
mod tests;

pub(crate) struct KeyboardPlugin;

impl Plugin for KeyboardPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<KeyboardPress>()
            .add_message::<KeyboardEffect>()
            .add_message::<KeyboardSuppression>()
            .add_message::<NativeKeyInput>()
            .add_observer(retire_streams)
            .add_systems(
                PreUpdate,
                (initialize, ApplyDeferred)
                    .chain()
                    .in_set(KeyboardInitializeSet),
            )
            .add_plugins((KeyboardGesturesPlugin, KeyboardRoutePlugin));
        #[cfg(target_os = "macos")]
        app.add_plugins(crate::driver::KeyboardNativePlugin);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct KeyboardInitializeSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct KeyboardRouteSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct KeyboardPublishSet;

#[derive(Component)]
pub(crate) struct KeyboardStream;

#[derive(Message, Clone, Debug)]
pub(crate) struct KeyboardPress {
    pub(crate) stream: Entity,
    pub(crate) token: u64,
    pub(crate) key_down: bool,
    pub(crate) window: Option<Entity>,
    pub(crate) input: NativeKeyInput,
    pub(crate) observed_at: Instant,
    pub(crate) overflowed: bool,
}

impl KeyboardPress {
    pub(super) fn combo(&self, key: KeyCode) -> KeyCombo {
        KeyCombo {
            key,
            modifiers: Modifiers {
                ctrl: self.input.modifiers.ctrl,
                alt: self.input.modifiers.alt,
                shift: self.input.modifiers.shift,
                super_key: self.input.modifiers.super_key,
            },
        }
    }
}

#[derive(Message, Clone, Copy, Debug)]
pub(crate) struct KeyboardEffect {
    pub(crate) stream: Entity,
    pub(crate) token: u64,
    pub(crate) forward: bool,
}

#[derive(Message, Clone)]
pub(crate) struct KeyboardSuppression {
    pub(crate) stream: Entity,
    pub(crate) keys: HashSet<NativeKey>,
    pub(crate) all_keys: bool,
}

fn initialize(
    keymaps: Query<(Entity, Ref<Keymap>)>,
    streams: Query<(Entity, &ChildOf), With<KeyboardStream>>,
    mut commands: Commands,
) {
    for (owner, keymap) in &keymaps {
        if !keymap.is_added() && streams.iter().any(|(_, parent)| parent.parent() == owner) {
            continue;
        }
        for (entity, parent) in &streams {
            if parent.parent() == owner {
                commands.entity(entity).despawn();
            }
        }
        commands.spawn((
            Name::new("Native keyboard stream"),
            KeyboardStream,
            NativeChord::default(),
            ChildOf(owner),
        ));
    }
}

fn retire_streams(
    removed: On<Remove<Keymap>>,
    streams: Query<(Entity, &ChildOf), With<KeyboardStream>>,
    mut commands: Commands,
) {
    for (entity, parent) in &streams {
        if parent.parent() == removed.event_target() {
            commands.entity(entity).despawn();
        }
    }
}
