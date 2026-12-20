use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_input::ButtonInput;
use bevy_input::keyboard::KeyCode;
use bevy_window::Window;
use std::time::{Duration, Instant};
use vmux_command::WriteCommandRequests;
use vmux_command::{Binding, Source, When};
use vmux_command::{KeyCombo, Keymap, KeymapMut, KeymapOps, Modifiers};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};
use vmux_input::NativeKeyCapture;
use vmux_setting::{SettingsLoadSet, SettingsSectionPlugin};

use crate::settings::ShortcutSettings;

struct ChordPrefixTimeout;

pub struct ShortcutInputPlugin;

#[derive(SystemSet, Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Initialize;

impl Plugin for ShortcutInputPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins((
            DeadlinePlugin::<ChordPrefixTimeout>::default(),
            SettingsSectionPlugin::<ShortcutSettings>::default(),
        ))
        .add_observer(retire_prefix)
        .add_observer(on_chord_prefix_timeout)
        .add_systems(PreUpdate, (initialize_prefix, ApplyDeferred).chain())
        .add_systems(
            Startup,
            sync.in_set(Initialize)
                .after(SettingsLoadSet)
                .after(vmux_command::BindCommands),
        )
        .add_systems(Update, sync.before(WriteCommandRequests))
        .add_systems(
            Update,
            (dispatch, sync_prefix_deadline)
                .chain()
                .in_set(WriteCommandRequests),
        );
    }
}

fn sync(
    settings: Option<Res<ShortcutSettings>>,
    definitions: Query<Ref<vmux_command::CommandDefinition>>,
    mut keymap: Single<&mut Keymap>,
) {
    let definitions_changed = definitions
        .iter()
        .any(|definition| definition.is_added() || definition.is_changed());
    let settings_changed = settings
        .as_ref()
        .is_some_and(|settings| settings.is_changed());
    if !keymap.is_added() && !definitions_changed && !settings_changed {
        return;
    }

    let definitions = definitions
        .iter()
        .map(|definition| (*definition).clone())
        .collect::<Vec<_>>();
    let mut next = Keymap::defaults_with(&definitions);
    if let Some(settings) = settings {
        let leader = settings.leader.to_key_combo();
        next.chord_timeout_ms = settings.chord_timeout_ms;
        if let Some(leader) = &leader {
            KeymapMut(&mut next).set_leader(leader);
        }

        let mut configured = Vec::new();
        for entry in &settings.bindings {
            let shortcut = match leader.as_ref() {
                Some(leader) => entry.binding.to_shortcut_with_leader(leader),
                None => entry.binding.to_shortcut(),
            };
            let Some(shortcut) = shortcut else { continue };
            let when = match entry.when.as_deref() {
                Some(raw) => {
                    let Some(parsed) = When::parse(raw) else {
                        tracing::warn!("ignoring shortcut binding with invalid when clause: {raw}");
                        continue;
                    };
                    Some(parsed)
                }
                None => None,
            };
            configured.push(Binding {
                shortcut,
                command: entry.command.clone(),
                when,
            });
        }
        KeymapMut(&mut next).extend(Source::Settings, configured);
    }

    keymap.set_if_neq(next);
}

#[derive(SystemParam)]
struct PressedKeys<'w> {
    keyboard: Option<Res<'w, ButtonInput<KeyCode>>>,
}

impl PressedKeys<'_> {
    fn modifiers(&self) -> Modifiers {
        let Some(keyboard) = &self.keyboard else {
            return Modifiers::default();
        };
        Modifiers {
            ctrl: keyboard.pressed(KeyCode::ControlLeft)
                || keyboard.pressed(KeyCode::ControlRight)
                || keyboard.just_pressed(KeyCode::ControlLeft)
                || keyboard.just_pressed(KeyCode::ControlRight),
            shift: keyboard.pressed(KeyCode::ShiftLeft)
                || keyboard.pressed(KeyCode::ShiftRight)
                || keyboard.just_pressed(KeyCode::ShiftLeft)
                || keyboard.just_pressed(KeyCode::ShiftRight),
            alt: keyboard.pressed(KeyCode::AltLeft)
                || keyboard.pressed(KeyCode::AltRight)
                || keyboard.just_pressed(KeyCode::AltLeft)
                || keyboard.just_pressed(KeyCode::AltRight),
            super_key: keyboard.pressed(KeyCode::SuperLeft)
                || keyboard.pressed(KeyCode::SuperRight)
                || keyboard.just_pressed(KeyCode::SuperLeft)
                || keyboard.just_pressed(KeyCode::SuperRight),
        }
    }

    fn just_pressed(&self) -> Vec<KeyCombo> {
        let Some(keyboard) = &self.keyboard else {
            return Vec::new();
        };
        let modifiers = self.modifiers();
        keyboard
            .get_just_pressed()
            .filter(|key| !Self::modifier(**key))
            .map(|key| KeyCombo {
                key: *key,
                modifiers,
            })
            .collect()
    }

    fn modifier(key: KeyCode) -> bool {
        matches!(
            key,
            KeyCode::ControlLeft
                | KeyCode::ControlRight
                | KeyCode::ShiftLeft
                | KeyCode::ShiftRight
                | KeyCode::AltLeft
                | KeyCode::AltRight
                | KeyCode::SuperLeft
                | KeyCode::SuperRight
        )
    }
}

#[derive(Component, Default)]
pub struct PendingPrefix {
    pub accepted: Option<(vmux_input::NativeKey, Instant)>,
    window: Option<Entity>,
}

fn initialize_prefix(
    keymaps: Query<Entity, (With<Keymap>, Without<PendingPrefix>)>,
    mut commands: Commands,
) {
    for entity in &keymaps {
        commands.entity(entity).insert(PendingPrefix::default());
    }
}

fn retire_prefix(removed: On<Remove<Keymap>>, mut commands: Commands) {
    commands
        .entity(removed.event_target())
        .try_remove::<(PendingPrefix, Deadline<ChordPrefixTimeout>)>();
}

fn on_chord_prefix_timeout(
    trigger: On<DeadlineReached<ChordPrefixTimeout>>,
    mut pending: Query<&mut PendingPrefix>,
) {
    if let Ok(mut state) = pending.get_mut(trigger.entity) {
        state.accepted = None;
    }
}

#[allow(clippy::type_complexity)]
fn sync_prefix_deadline(
    keymaps: Query<
        (
            Entity,
            &Keymap,
            &PendingPrefix,
            Option<&Deadline<ChordPrefixTimeout>>,
        ),
        Changed<PendingPrefix>,
    >,
    mut commands: Commands,
) {
    for (entity, keymap, state, deadline) in &keymaps {
        if let Some((_, accepted_at)) = state.accepted {
            let at = accepted_at
                .checked_add(Duration::from_millis(keymap.chord_timeout_ms))
                .or_else(|| accepted_at.checked_add(Duration::from_secs(u64::from(u32::MAX))))
                .unwrap_or(accepted_at);
            if deadline.is_none_or(|current| current.at != at) {
                commands
                    .entity(entity)
                    .insert(Deadline::<ChordPrefixTimeout>::at(at));
            }
        } else if deadline.is_some() {
            commands
                .entity(entity)
                .remove::<Deadline<ChordPrefixTimeout>>();
        }
    }
}

type NativeKeyClaims<'w, 's> = Query<
    'w,
    's,
    &'static vmux_input::NativeKey,
    Or<(
        With<vmux_input::ConsumesNativeKey>,
        With<vmux_input::PassesNativeKey>,
    )>,
>;

#[allow(clippy::too_many_arguments)]
fn dispatch(
    input: PressedKeys,
    bindings: Single<(Ref<Keymap>, &mut PendingPrefix)>,
    windows: Query<(
        Entity,
        &Window,
        Has<vmux_ecs::Active>,
        Has<vmux_ecs::TuiWindow>,
    )>,
    contexts: Query<&vmux_input::KeyboardContext>,
    clock: Option<Res<Clock>>,
    mut invocations: MessageWriter<vmux_command::CommandInvocation>,
    user: Query<Entity, With<vmux_ecs::team::User>>,
    capture: Query<(), With<NativeKeyCapture>>,
    claims: NativeKeyClaims,
) {
    let (bindings, mut state) = bindings.into_inner();
    if windows
        .iter()
        .any(|(_, window, _, is_tui)| is_tui && window.focused)
    {
        if state.accepted.is_some() {
            state.accepted = None;
        }
        return;
    }
    let window = windows
        .iter()
        .find_map(|(entity, _, active, is_tui)| (active && !is_tui).then_some(entity));
    let text_entry = contexts
        .single()
        .is_ok_and(|context| context.text_entry_owns_keys);
    if (bindings.is_changed() || state.window != window || text_entry) && state.accepted.is_some() {
        state.accepted = None;
    }
    if state.window != window {
        state.window = window;
    }
    if !capture.is_empty() {
        if state.accepted.is_some() {
            state.accepted = None;
        }
        return;
    }
    let caller = user.single().unwrap_or(Entity::PLACEHOLDER);
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    let timeout = Duration::from_millis(bindings.chord_timeout_ms);
    if state
        .accepted
        .is_some_and(|(_, instant)| now.saturating_duration_since(instant) > timeout)
    {
        state.accepted = None;
    }
    let just_pressed = input.just_pressed();
    if let Some((prefix, instant)) = state.accepted {
        if now.saturating_duration_since(instant) <= timeout
            && let Some(cmd) = just_pressed
                .iter()
                .find_map(|pressed| KeymapOps(&bindings).chord(&KeyCombo::from(prefix), pressed))
        {
            invocations.write(vmux_command::CommandInvocation::new(caller, cmd));
            state.accepted = None;
            return;
        }
        if just_pressed.is_empty() {
            return;
        }
        state.accepted = None;
    }
    for (index, pressed) in just_pressed.iter().enumerate() {
        let has_modifier =
            pressed.modifiers.ctrl || pressed.modifiers.alt || pressed.modifiers.super_key;
        let claimed = claims.iter().any(|claim| {
            claim.key == pressed.key
                && claim.modifiers.ctrl == pressed.modifiers.ctrl
                && claim.modifiers.alt == pressed.modifiers.alt
                && claim.modifiers.shift == pressed.modifiers.shift
                && claim.modifiers.super_key == pressed.modifiers.super_key
        });
        if !claimed
            && (has_modifier || !text_entry)
            && let Some(cmd) = KeymapOps(&bindings).direct(pressed)
        {
            invocations.write(vmux_command::CommandInvocation::new(caller, cmd));
            return;
        }
        if !text_entry && KeymapOps(&bindings).has_chord_prefix(pressed) {
            if let Some(cmd) = just_pressed.iter().enumerate().find_map(|(idx, second)| {
                (idx != index)
                    .then(|| KeymapOps(&bindings).chord(pressed, second))
                    .flatten()
            }) {
                invocations.write(vmux_command::CommandInvocation::new(caller, cmd));
                return;
            }
            state.accepted = Some((
                vmux_input::NativeKey {
                    key: pressed.key,
                    modifiers: vmux_api::input::KeyModifiers {
                        ctrl: pressed.modifiers.ctrl,
                        alt: pressed.modifiers.alt,
                        shift: pressed.modifiers.shift,
                        super_key: pressed.modifiers.super_key,
                    },
                },
                now,
            ));
            return;
        }
    }
}

#[cfg(test)]
mod tests;
