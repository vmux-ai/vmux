use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_input::keyboard::{KeyCode, KeyboardInput};
use bevy_input::{ButtonInput, ButtonState};
use bevy_window::Window;
use std::time::{Duration, Instant};
use vmux_command::WriteCommandRequests;
use vmux_command::{Binding, ChordLookup, Source, When};
use vmux_command::{KeyCombo, Keymap, KeymapMut, KeymapOps, Modifiers, Shortcut};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};
use vmux_input::NativeKeyCapture;
use vmux_setting::{SettingsLoadSet, SettingsSectionPlugin};

use crate::settings::{ShortcutDef, ShortcutSettings};

struct ChordPrefixTimeout;
struct ChordRepeatTimeout;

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
            DeadlinePlugin::<ChordRepeatTimeout>::default(),
            SettingsSectionPlugin::<ShortcutSettings>::default(),
        ))
        .add_observer(retire_prefix)
        .add_observer(on_chord_prefix_timeout)
        .add_observer(on_chord_repeat_timeout)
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
        next.leader = leader;
        next.chord_timeout_ms = settings.chord_timeout_ms;
        next.repeat_timeout_ms = settings.repeat_timeout_ms;
        if let Some(leader) = &leader {
            for (source, binding) in &mut next.bindings {
                if let Shortcut::Chord(prefix, second) = &mut binding.shortcut {
                    let is_leader_double = *source == Source::Default && *prefix == *second;
                    *prefix = *leader;
                    if is_leader_double {
                        *second = *leader;
                    }
                }
            }
        }

        let mut configured = Vec::new();
        for entry in &settings.bindings {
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
            if matches!(entry.binding, ShortcutDef::Unbind) {
                next.bindings.retain(|(source, binding)| {
                    if *source != Source::Default || binding.command != entry.command {
                        return true;
                    }
                    match when.as_ref() {
                        Some(target) => binding.when.as_ref() != Some(target),
                        None => false,
                    }
                });
                continue;
            }
            let shortcut = match leader.as_ref() {
                Some(leader) => entry.binding.to_shortcut_with_leader(leader),
                None => entry.binding.to_shortcut(),
            };
            let Some(shortcut) = shortcut else { continue };
            configured.push(Binding {
                shortcut,
                command: entry.command.clone(),
                when,
                repeatable: entry.repeatable,
            });
        }
        KeymapMut(&mut next).extend(Source::Settings, configured);
    }

    keymap.set_if_neq(next);
}

#[derive(SystemParam)]
struct PressedKeys<'w, 's> {
    keyboard: Option<Res<'w, ButtonInput<KeyCode>>>,
    events: Option<MessageReader<'w, 's, KeyboardInput>>,
}

impl PressedKeys<'_, '_> {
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

    fn just_pressed(&mut self, allow_repeat: bool) -> Vec<KeyCombo> {
        let modifiers = self.modifiers();
        let mut pressed = Vec::new();
        if let Some(keyboard) = &self.keyboard {
            for key in keyboard.get_just_pressed() {
                if !Self::modifier(*key) {
                    pressed.push(KeyCombo {
                        key: *key,
                        modifiers,
                    });
                }
            }
        }
        if let Some(events) = self.events.as_mut() {
            if allow_repeat {
                for event in events.read() {
                    if event.state == ButtonState::Pressed
                        && event.repeat
                        && !Self::modifier(event.key_code)
                    {
                        let combo = KeyCombo {
                            key: event.key_code,
                            modifiers,
                        };
                        if !pressed.contains(&combo) {
                            pressed.push(combo);
                        }
                    }
                }
            } else {
                events.clear();
            }
        }
        pressed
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
    pub repeating: bool,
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
    commands.entity(removed.event_target()).try_remove::<(
        PendingPrefix,
        Deadline<ChordPrefixTimeout>,
        Deadline<ChordRepeatTimeout>,
    )>();
}

fn on_chord_prefix_timeout(
    trigger: On<DeadlineReached<ChordPrefixTimeout>>,
    mut pending: Query<&mut PendingPrefix>,
) {
    if let Ok(mut state) = pending.get_mut(trigger.entity) {
        state.accepted = None;
        state.repeating = false;
    }
}

fn on_chord_repeat_timeout(
    trigger: On<DeadlineReached<ChordRepeatTimeout>>,
    mut pending: Query<&mut PendingPrefix>,
) {
    if let Ok(mut state) = pending.get_mut(trigger.entity) {
        state.accepted = None;
        state.repeating = false;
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
            Option<&Deadline<ChordRepeatTimeout>>,
        ),
        Changed<PendingPrefix>,
    >,
    mut commands: Commands,
) {
    for (entity, keymap, state, prefix_deadline, repeat_deadline) in &keymaps {
        let mut target = commands.entity(entity);
        let Some((_, accepted_at)) = state.accepted else {
            if prefix_deadline.is_some() {
                target.remove::<Deadline<ChordPrefixTimeout>>();
            }
            if repeat_deadline.is_some() {
                target.remove::<Deadline<ChordRepeatTimeout>>();
            }
            continue;
        };
        let timeout_ms = if state.repeating {
            keymap.repeat_timeout_ms
        } else {
            keymap.chord_timeout_ms
        };
        let at = accepted_at
            .checked_add(Duration::from_millis(timeout_ms))
            .or_else(|| accepted_at.checked_add(Duration::from_secs(u64::from(u32::MAX))))
            .unwrap_or(accepted_at);
        if state.repeating {
            if prefix_deadline.is_some() {
                target.remove::<Deadline<ChordPrefixTimeout>>();
            }
            if repeat_deadline.is_none_or(|current| current.at != at) {
                target.insert(Deadline::<ChordRepeatTimeout>::at(at));
            }
        } else {
            if repeat_deadline.is_some() {
                target.remove::<Deadline<ChordRepeatTimeout>>();
            }
            if prefix_deadline.is_none_or(|current| current.at != at) {
                target.insert(Deadline::<ChordPrefixTimeout>::at(at));
            }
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

#[derive(SystemParam)]
struct PrefixDispatch<'w, 's> {
    bindings: Single<'w, 's, (Ref<'static, Keymap>, &'static mut PendingPrefix)>,
    invocations: MessageWriter<'w, vmux_command::CommandInvocation>,
}

impl PrefixDispatch<'_, '_> {
    fn clear(&mut self) {
        let state = &mut self.bindings.1;
        if state.accepted.is_some() || state.repeating {
            state.accepted = None;
            state.repeating = false;
        }
    }

    fn native_key(combo: KeyCombo) -> vmux_input::NativeKey {
        vmux_input::NativeKey {
            key: combo.key,
            modifiers: vmux_api::input::KeyModifiers {
                ctrl: combo.modifiers.ctrl,
                alt: combo.modifiers.alt,
                shift: combo.modifiers.shift,
                super_key: combo.modifiers.super_key,
            },
        }
    }

    fn handle_pending(&mut self, just_pressed: &[KeyCombo], now: Instant, caller: Entity) -> bool {
        let Some((prefix, _)) = self.bindings.1.accepted else {
            return false;
        };
        if just_pressed.is_empty() {
            return true;
        }
        if just_pressed.iter().any(KeyCombo::is_bare_escape) {
            self.clear();
            return true;
        }
        let prefix_combo = KeyCombo::from(prefix);
        if self.bindings.1.repeating {
            let mut matched_repeat: Option<vmux_command::ChordMatch> = None;
            let mut rearmed_prefix = false;
            for pressed in just_pressed {
                if *pressed == prefix_combo {
                    rearmed_prefix = true;
                    continue;
                }
                if self.bindings.0.repeat_timeout_ms > 0
                    && let Some(matched) =
                        ChordLookup::from((&*self.bindings.0, prefix_combo, *pressed)).0
                    && matched.repeatable
                {
                    if matched_repeat.is_none() {
                        matched_repeat = Some(matched);
                    }
                    continue;
                }
                self.clear();
                return false;
            }
            if rearmed_prefix {
                self.bindings.1.accepted = Some((prefix, now));
                self.bindings.1.repeating = false;
                return true;
            }
            if let Some(matched) = matched_repeat {
                self.invocations.write(vmux_command::CommandInvocation::new(
                    caller,
                    matched.command,
                ));
                self.bindings.1.accepted = Some((prefix, now));
                self.bindings.1.repeating = true;
                return true;
            }
            self.clear();
            return false;
        }
        if let Some(matched) = just_pressed
            .iter()
            .find_map(|pressed| ChordLookup::from((&*self.bindings.0, prefix_combo, *pressed)).0)
        {
            self.invocations.write(vmux_command::CommandInvocation::new(
                caller,
                matched.command,
            ));
            if matched.repeatable && self.bindings.0.repeat_timeout_ms > 0 {
                self.bindings.1.accepted = Some((prefix, now));
                self.bindings.1.repeating = true;
            } else {
                self.clear();
            }
            return true;
        }
        self.clear();
        false
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch(
    mut input: PressedKeys,
    mut prefix: PrefixDispatch,
    windows: Query<(
        Entity,
        &Window,
        Has<vmux_ecs::Active>,
        Has<vmux_ecs::TuiWindow>,
    )>,
    contexts: Query<&vmux_input::KeyboardContext>,
    clock: Option<Res<Clock>>,
    user: Query<Entity, With<vmux_ecs::team::User>>,
    capture: Query<(), With<NativeKeyCapture>>,
    claims: NativeKeyClaims,
) {
    if windows
        .iter()
        .any(|(_, window, _, is_tui)| is_tui && window.focused)
    {
        prefix.clear();
        return;
    }
    let window = windows
        .iter()
        .find_map(|(entity, _, active, is_tui)| (active && !is_tui).then_some(entity));
    let blurred = window.is_some_and(|w| windows.get(w).is_ok_and(|(_, win, _, _)| !win.focused));
    let text_entry = contexts
        .single()
        .is_ok_and(|context| context.text_entry_owns_keys);
    if prefix.bindings.0.is_changed() || prefix.bindings.1.window != window || blurred || text_entry
    {
        prefix.clear();
    }
    if prefix.bindings.1.window != window {
        prefix.bindings.1.window = window;
    }
    if !capture.is_empty() {
        prefix.clear();
        return;
    }
    let caller = user.single().unwrap_or(Entity::PLACEHOLDER);
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    let timeout_ms = if prefix.bindings.1.repeating {
        prefix.bindings.0.repeat_timeout_ms
    } else {
        prefix.bindings.0.chord_timeout_ms
    };
    if prefix.bindings.1.accepted.is_some_and(|(_, instant)| {
        now.saturating_duration_since(instant) > Duration::from_millis(timeout_ms)
    }) {
        prefix.clear();
    }
    let just_pressed = input.just_pressed(prefix.bindings.1.repeating);
    if prefix.handle_pending(&just_pressed, now, caller) {
        return;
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
            && let Some(cmd) = KeymapOps(&prefix.bindings.0).direct(pressed)
        {
            prefix
                .invocations
                .write(vmux_command::CommandInvocation::new(caller, cmd));
            return;
        }
        if !text_entry && KeymapOps(&prefix.bindings.0).has_chord_prefix(pressed) {
            if let Some(matched) = just_pressed.iter().enumerate().find_map(|(idx, second)| {
                (idx != index)
                    .then(|| ChordLookup::from((&*prefix.bindings.0, *pressed, *second)).0)
                    .flatten()
            }) {
                prefix
                    .invocations
                    .write(vmux_command::CommandInvocation::new(
                        caller,
                        matched.command,
                    ));
                if matched.repeatable && prefix.bindings.0.repeat_timeout_ms > 0 {
                    prefix.bindings.1.accepted = Some((PrefixDispatch::native_key(*pressed), now));
                    prefix.bindings.1.repeating = true;
                }
                return;
            }
            prefix.bindings.1.accepted = Some((PrefixDispatch::native_key(*pressed), now));
            prefix.bindings.1.repeating = false;
            return;
        }
    }
}

#[cfg(test)]
mod tests;
