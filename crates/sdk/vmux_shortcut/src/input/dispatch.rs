use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::keyboard::{KeyCode, KeyboardInput};
use bevy_input::{ButtonInput, ButtonState};
use bevy_window::Window;
use vmux_api::input::KeyModifiers;
use vmux_ecs::input::{
    ConsumesNativeKey, KeyboardContext, NativeKey, NativeKeyCapture, PassesNativeKey,
};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};
use vmux_ecs::{Active, BypassKeymap, CascadeRemovePlugin, CommandCaller, DomainSet};
use vmux_manifest::command::{
    BareEscape, ChordLookup, ChordMatch, CommandInvocation, DirectCommand, HasChordPrefix,
    KeyCombo, Keymap, Modifiers,
};

use super::PendingPrefix;

struct ChordPrefixTimeout;
struct ChordRepeatTimeout;

#[derive(Message)]
struct PressedCombos(Vec<KeyCombo>);

#[derive(Message)]
struct UnmatchedCombos(Vec<KeyCombo>);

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
        .add_message::<PressedCombos>()
        .add_message::<UnmatchedCombos>()
        .add_observer(initialize_prefix)
        .add_observer(on_chord_prefix_timeout)
        .add_observer(on_chord_repeat_timeout)
        .add_systems(
            Update,
            (
                sync_prefix_window,
                collect_pressed_combos,
                emit_pending,
                emit_direct,
            )
                .chain()
                .in_set(DomainSet::Command),
        )
        .add_systems(
            Update,
            sync_prefix_deadline
                .after(emit_direct)
                .in_set(DomainSet::Command),
        );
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
                target.insert(Deadline::<ChordRepeatTimeout>::from(at));
            }
        } else {
            if repeat_deadline.is_some() {
                target.remove::<Deadline<ChordRepeatTimeout>>();
            }
            if prefix_deadline.is_none_or(|current| current.at != at) {
                target.insert(Deadline::<ChordPrefixTimeout>::from(at));
            }
        }
    }
}

fn sync_prefix_window(
    mut bindings: Single<(Ref<Keymap>, &mut PendingPrefix)>,
    windows: Query<(Entity, &Window, Has<Active>, Has<BypassKeymap>)>,
    contexts: Query<&KeyboardContext>,
    capture: Query<(), With<NativeKeyCapture>>,
    clock: Option<Res<Clock>>,
) {
    let (keymap, pending) = &mut *bindings;
    if windows
        .iter()
        .any(|(_, window, _, suppressed)| suppressed && window.focused)
    {
        if pending.accepted.is_some() || pending.repeating {
            pending.accepted = None;
            pending.repeating = false;
        }
        pending.suppressed = true;
        return;
    }
    let window = windows
        .iter()
        .find_map(|(entity, _, active, suppressed)| (active && !suppressed).then_some(entity));
    let blurred = window.is_some_and(|w| windows.get(w).is_ok_and(|(_, win, _, _)| !win.focused));
    let text_entry = contexts
        .single()
        .is_ok_and(|context| context.text_entry_owns_keys);
    if (keymap.is_changed() || pending.window != window || blurred || text_entry)
        && (pending.accepted.is_some() || pending.repeating)
    {
        pending.accepted = None;
        pending.repeating = false;
    }
    if pending.window != window {
        pending.window = window;
    }
    pending.text_entry = text_entry;
    if !capture.is_empty() {
        if pending.accepted.is_some() || pending.repeating {
            pending.accepted = None;
            pending.repeating = false;
        }
        pending.suppressed = true;
        return;
    }
    pending.suppressed = false;
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let timeout_ms = if pending.repeating {
        keymap.repeat_timeout_ms
    } else {
        keymap.chord_timeout_ms
    };
    if pending.accepted.is_some_and(|(_, instant)| {
        now.saturating_duration_since(instant) > Duration::from_millis(timeout_ms)
    }) {
        pending.accepted = None;
        pending.repeating = false;
    }
}

fn collect_pressed_combos(
    keyboard: Option<Res<ButtonInput<KeyCode>>>,
    mut events: Option<MessageReader<KeyboardInput>>,
    pending: Single<&PendingPrefix>,
    mut out: MessageWriter<PressedCombos>,
) {
    if pending.suppressed {
        return;
    }
    let modifiers = match &keyboard {
        Some(keyboard) => Modifiers {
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
        },
        None => Modifiers::default(),
    };
    let is_modifier = |key: KeyCode| {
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
    };
    let mut pressed = Vec::new();
    if let Some(keyboard) = &keyboard {
        for key in keyboard.get_just_pressed() {
            if !is_modifier(*key) {
                pressed.push(KeyCombo {
                    key: *key,
                    modifiers,
                });
            }
        }
    }
    if let Some(events) = events.as_mut() {
        if pending.repeating {
            for event in events.read() {
                if event.state == ButtonState::Pressed
                    && event.repeat
                    && !is_modifier(event.key_code)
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
    if !pressed.is_empty() {
        out.write(PressedCombos(pressed));
    }
}

fn emit_pending(
    mut incoming: PopulatedMessageReader<PressedCombos>,
    mut bindings: Single<(&Keymap, &mut PendingPrefix)>,
    mut invocations: MessageWriter<CommandInvocation>,
    mut unmatched: MessageWriter<UnmatchedCombos>,
    callers: Query<Entity, With<CommandCaller>>,
    clock: Option<Res<Clock>>,
) {
    let caller = callers.single().unwrap_or(Entity::PLACEHOLDER);
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let (keymap, pending) = &mut *bindings;
    for PressedCombos(just_pressed) in incoming.read() {
        let Some((prefix, _)) = pending.accepted else {
            unmatched.write(UnmatchedCombos(just_pressed.clone()));
            continue;
        };
        if just_pressed.iter().any(|combo| BareEscape::from(combo).0) {
            pending.accepted = None;
            pending.repeating = false;
            continue;
        }
        let prefix_combo = KeyCombo::from(prefix);
        if pending.repeating {
            let mut matched_repeat: Option<ChordMatch> = None;
            let mut rearmed_prefix = false;
            let mut broke = false;
            for pressed in just_pressed {
                if *pressed == prefix_combo {
                    rearmed_prefix = true;
                    continue;
                }
                if keymap.repeat_timeout_ms > 0
                    && let Some(matched) = ChordLookup::from((*keymap, prefix_combo, *pressed)).0
                    && matched.repeatable
                {
                    if matched_repeat.is_none() {
                        matched_repeat = Some(matched);
                    }
                    continue;
                }
                broke = true;
                break;
            }
            if !broke && rearmed_prefix {
                pending.accepted = Some((prefix, now));
                pending.repeating = false;
                continue;
            }
            if !broke && let Some(matched) = matched_repeat {
                invocations.write(CommandInvocation::from((caller, matched.command)));
                pending.accepted = Some((prefix, now));
                pending.repeating = true;
                continue;
            }
            pending.accepted = None;
            pending.repeating = false;
            unmatched.write(UnmatchedCombos(just_pressed.clone()));
            continue;
        }
        if let Some(matched) = just_pressed
            .iter()
            .find_map(|pressed| ChordLookup::from((*keymap, prefix_combo, *pressed)).0)
        {
            invocations.write(CommandInvocation::from((caller, matched.command)));
            if matched.repeatable && keymap.repeat_timeout_ms > 0 {
                pending.accepted = Some((prefix, now));
                pending.repeating = true;
            } else {
                pending.accepted = None;
                pending.repeating = false;
            }
            continue;
        }
        pending.accepted = None;
        pending.repeating = false;
        unmatched.write(UnmatchedCombos(just_pressed.clone()));
    }
}

fn emit_direct(
    mut incoming: PopulatedMessageReader<UnmatchedCombos>,
    mut bindings: Single<(&Keymap, &mut PendingPrefix)>,
    mut invocations: MessageWriter<CommandInvocation>,
    callers: Query<Entity, With<CommandCaller>>,
    clock: Option<Res<Clock>>,
    claims: Query<&NativeKey, Or<(With<ConsumesNativeKey>, With<PassesNativeKey>)>>,
) {
    let caller = callers.single().unwrap_or(Entity::PLACEHOLDER);
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let (keymap, pending) = &mut *bindings;
    let text_entry = pending.text_entry;
    for UnmatchedCombos(just_pressed) in incoming.read() {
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
                && let Some(cmd) = DirectCommand::from((*keymap, pressed)).0
            {
                invocations.write(CommandInvocation::from((caller, cmd)));
                break;
            }
            if !text_entry && HasChordPrefix::from((*keymap, pressed)).0 {
                let native = NativeKey {
                    key: pressed.key,
                    modifiers: KeyModifiers {
                        ctrl: pressed.modifiers.ctrl,
                        alt: pressed.modifiers.alt,
                        shift: pressed.modifiers.shift,
                        super_key: pressed.modifiers.super_key,
                    },
                };
                if let Some(matched) = just_pressed.iter().enumerate().find_map(|(idx, second)| {
                    (idx != index)
                        .then(|| ChordLookup::from((*keymap, *pressed, *second)).0)
                        .flatten()
                }) {
                    invocations.write(CommandInvocation::from((caller, matched.command)));
                    if matched.repeatable && keymap.repeat_timeout_ms > 0 {
                        pending.accepted = Some((native, now));
                        pending.repeating = true;
                    }
                    break;
                }
                pending.accepted = Some((native, now));
                pending.repeating = false;
                break;
            }
        }
    }
}
