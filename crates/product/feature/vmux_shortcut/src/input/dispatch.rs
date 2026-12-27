use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_input::keyboard::{KeyCode, KeyboardInput};
use bevy_input::{ButtonInput, ButtonState};
use bevy_window::Window;
use vmux_ecs::input::NativeKeyCapture;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};
use vmux_ecs::{CascadeRemovePlugin, DomainSet};
use vmux_feature::command::{ChordLookup, KeyCombo, Keymap, Modifiers};

use super::PendingPrefix;

struct ChordPrefixTimeout;
struct ChordRepeatTimeout;

pub(super) struct ShortcutDispatchPlugin;

impl Plugin for ShortcutDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<ChordPrefixTimeout>::default(),
            DeadlinePlugin::<ChordRepeatTimeout>::default(),
            CascadeRemovePlugin::<
                Keymap,
                (
                    PendingPrefix,
                    Deadline<ChordPrefixTimeout>,
                    Deadline<ChordRepeatTimeout>,
                ),
            >::default(),
        ))
        .add_observer(initialize_prefix)
        .add_observer(on_chord_prefix_timeout)
        .add_observer(on_chord_repeat_timeout)
        .add_systems(
            Update,
            (dispatch, sync_prefix_deadline)
                .chain()
                .in_set(DomainSet::Command),
        );
    }
}

#[derive(SystemParam)]
struct ShortcutInput<'w, 's> {
    keyboard: Option<Res<'w, ButtonInput<KeyCode>>>,
    events: Option<MessageReader<'w, 's, KeyboardInput>>,
    capture: Query<'w, 's, (), With<NativeKeyCapture>>,
}

impl ShortcutInput<'_, '_> {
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

#[derive(SystemParam)]
struct PrefixOutput<'w, 's> {
    bindings: Single<'w, 's, (Ref<'static, Keymap>, &'static mut PendingPrefix)>,
    invocations: MessageWriter<'w, vmux_feature::command::CommandInvocation>,
    user: Query<'w, 's, Entity, With<vmux_contract::team::User>>,
}

impl PrefixOutput<'_, '_> {
    fn clear(&mut self) {
        let state = &mut self.bindings.1;
        if state.accepted.is_some() || state.repeating {
            state.accepted = None;
            state.repeating = false;
        }
    }

    fn caller(&self) -> Entity {
        self.user.single().unwrap_or(Entity::PLACEHOLDER)
    }

    fn native_key(combo: KeyCombo) -> vmux_ecs::input::NativeKey {
        vmux_ecs::input::NativeKey {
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
            let mut matched_repeat: Option<vmux_feature::command::ChordMatch> = None;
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
                self.invocations
                    .write(vmux_feature::command::CommandInvocation::new(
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
            self.invocations
                .write(vmux_feature::command::CommandInvocation::new(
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

fn initialize_prefix(
    added: On<Add<Keymap>>,
    existing: Query<(), With<PendingPrefix>>,
    mut commands: Commands,
) {
    let entity = added.event_target();
    if !existing.contains(entity) {
        commands.entity(entity).try_insert(PendingPrefix::default());
    }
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

fn sync_prefix_deadline(
    keymaps: Populated<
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

fn dispatch(
    mut input: ShortcutInput,
    mut prefix: PrefixOutput,
    windows: Query<(
        Entity,
        &Window,
        Has<vmux_ecs::Active>,
        Has<vmux_contract::TuiWindow>,
    )>,
    contexts: Query<&vmux_ecs::input::KeyboardContext>,
    clock: Option<Res<Clock>>,
    claims: Query<
        &vmux_ecs::input::NativeKey,
        Or<(
            With<vmux_ecs::input::ConsumesNativeKey>,
            With<vmux_ecs::input::PassesNativeKey>,
        )>,
    >,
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
    if !input.capture.is_empty() {
        prefix.clear();
        return;
    }
    let caller = prefix.caller();
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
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
            && let Some(cmd) = prefix.bindings.0.direct(pressed)
        {
            prefix
                .invocations
                .write(vmux_feature::command::CommandInvocation::new(caller, cmd));
            return;
        }
        if !text_entry && prefix.bindings.0.has_chord_prefix(pressed) {
            if let Some(matched) = just_pressed.iter().enumerate().find_map(|(idx, second)| {
                (idx != index)
                    .then(|| ChordLookup::from((&*prefix.bindings.0, *pressed, *second)).0)
                    .flatten()
            }) {
                prefix
                    .invocations
                    .write(vmux_feature::command::CommandInvocation::new(
                        caller,
                        matched.command,
                    ));
                if matched.repeatable && prefix.bindings.0.repeat_timeout_ms > 0 {
                    prefix.bindings.1.accepted = Some((PrefixOutput::native_key(*pressed), now));
                    prefix.bindings.1.repeating = true;
                }
                return;
            }
            prefix.bindings.1.accepted = Some((PrefixOutput::native_key(*pressed), now));
            prefix.bindings.1.repeating = false;
            return;
        }
    }
}
