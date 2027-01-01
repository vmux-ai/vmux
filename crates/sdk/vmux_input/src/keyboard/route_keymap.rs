use std::collections::HashSet;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::prelude::*;
use vmux_api::input::KeyModifiers;
use vmux_ecs::Active;
use vmux_manifest::command::{
    BareEscape, ChordLookup, CommandInvocation, DirectCommand, HasChordPrefix, KeyCombo, Keymap,
    Shortcut,
};

use crate::{
    CommandCaller, ConsumesNativeKey, KeyboardContext, NativeKey, NativeKeyCapture, NativeKeyInput,
    PassesNativeKey,
};

use super::route::{NativeChord, NativePrefix, RoutePhase, UnclaimedPress};
use super::{KeyboardEffect, KeyboardPublishSet, KeyboardStream, KeyboardSuppression};

pub(super) struct KeyboardKeymapPlugin;

impl Plugin for KeyboardKeymapPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, resolve_bindings.in_set(RoutePhase::Keymap))
            .add_systems(PostUpdate, release_capture)
            .add_systems(Last, publish_suppression.in_set(KeyboardPublishSet));
    }
}

#[derive(Clone, Copy)]
struct NativeKeyFromCombo(NativeKey);

impl From<&KeyCombo> for NativeKeyFromCombo {
    fn from(combo: &KeyCombo) -> Self {
        Self(NativeKey {
            key: combo.key,
            modifiers: KeyModifiers {
                ctrl: combo.modifiers.ctrl,
                alt: combo.modifiers.alt,
                shift: combo.modifiers.shift,
                super_key: combo.modifiers.super_key,
            },
        })
    }
}

#[derive(Clone, Copy)]
struct NativeDirectCombo(bool);

impl From<(&KeyCombo, bool)> for NativeDirectCombo {
    fn from((combo, text_entry): (&KeyCombo, bool)) -> Self {
        if combo.modifiers.ctrl || combo.modifiers.alt || combo.modifiers.super_key {
            return Self(true);
        }
        if matches!(
            combo.key,
            KeyCode::F1
                | KeyCode::F2
                | KeyCode::F3
                | KeyCode::F4
                | KeyCode::F5
                | KeyCode::F6
                | KeyCode::F7
                | KeyCode::F8
                | KeyCode::F9
                | KeyCode::F10
                | KeyCode::F11
                | KeyCode::F12
        ) {
            return Self(true);
        }
        Self(combo.key == KeyCode::Escape && !text_entry)
    }
}

fn resolve_bindings(
    mut presses: PopulatedMessageReader<UnclaimedPress>,
    mut streams: Query<(&ChildOf, &mut NativeChord), With<KeyboardStream>>,
    maps: Query<&Keymap>,
    contexts: Query<&KeyboardContext>,
    callers: Query<Entity, With<CommandCaller>>,
    mut invocations: MessageWriter<CommandInvocation>,
    mut effects: MessageWriter<KeyboardEffect>,
) {
    let text_entry = contexts
        .single()
        .is_ok_and(|context| context.text_entry_owns_keys);
    let caller = callers.single().unwrap_or(Entity::PLACEHOLDER);
    for press in presses.read() {
        let Ok((parent, mut chord)) = streams.get_mut(press.stream) else {
            continue;
        };
        if press.clear_prefix_only {
            chord.prefix = None;
            continue;
        }
        let Ok(map) = maps.get(parent.parent()) else {
            continue;
        };
        let combo = KeyCombo::from(NativeKey {
            key: press.key,
            modifiers: press.modifiers,
        });
        if chord.prefix.as_ref().is_some_and(|prefix| {
            let timeout = if prefix.repeating {
                map.repeat_timeout_ms
            } else {
                map.chord_timeout_ms
            };
            press
                .observed_at
                .saturating_duration_since(prefix.accepted_at)
                > Duration::from_millis(timeout)
        }) {
            chord.prefix = None;
        }
        let mut matched_chord = None;
        if let Some(prefix) = chord.prefix.take() {
            if BareEscape::from(&combo).0 {
                matched_chord = Some((true, None));
            } else {
                let prefix_combo = KeyCombo::from(prefix.key);
                if prefix.repeating {
                    if combo == prefix_combo {
                        chord.prefix = Some(NativePrefix {
                            key: prefix.key,
                            accepted_at: press.observed_at,
                            repeating: false,
                        });
                        matched_chord = Some((true, None));
                    } else if let Some(matched) = ChordLookup::from((map, prefix_combo, combo)).0
                        && matched.repeatable
                        && map.repeat_timeout_ms > 0
                    {
                        chord.prefix = Some(NativePrefix {
                            key: prefix.key,
                            accepted_at: press.observed_at,
                            repeating: true,
                        });
                        matched_chord = Some((true, Some(matched.command)));
                    }
                } else if let Some(matched) = ChordLookup::from((map, prefix_combo, combo)).0 {
                    if matched.repeatable && map.repeat_timeout_ms > 0 {
                        chord.prefix = Some(NativePrefix {
                            key: prefix.key,
                            accepted_at: press.observed_at,
                            repeating: true,
                        });
                    }
                    matched_chord = Some((true, Some(matched.command)));
                }
            }
        }
        let (consumed, command) = if let Some(result) = matched_chord {
            result
        } else if let Some(command) = DirectCommand::from((map, &combo)).0 {
            if NativeDirectCombo::from((&combo, text_entry)).0 {
                (true, Some(command))
            } else {
                (false, None)
            }
        } else if !text_entry && HasChordPrefix::from((map, &combo)).0 {
            chord.prefix = Some(NativePrefix {
                key: NativeKeyFromCombo::from(&combo).0,
                accepted_at: press.observed_at,
                repeating: false,
            });
            (true, None)
        } else {
            (false, None)
        };
        if let Some(command) = command {
            invocations.write(CommandInvocation::from((caller, command)));
        }
        effects.write(KeyboardEffect {
            stream: press.stream,
            token: press.token,
            forward: !consumed,
        });
    }
}

fn publish_suppression(
    streams: Populated<(Entity, &ChildOf, &NativeChord), With<KeyboardStream>>,
    maps: Query<&Keymap>,
    contexts: Query<&KeyboardContext>,
    captures: Query<(), With<NativeKeyCapture>>,
    claims: Query<
        (
            Entity,
            &NativeKey,
            Has<ConsumesNativeKey>,
            Has<PassesNativeKey>,
        ),
        With<Active>,
    >,
    mut masks: MessageWriter<KeyboardSuppression>,
) {
    let text_entry = contexts
        .single()
        .is_ok_and(|context| context.text_entry_owns_keys);
    for (stream, parent, chord) in &streams {
        let Ok(map) = maps.get(parent.parent()) else {
            continue;
        };
        let mut keys = HashSet::new();
        for (_, binding) in &map.bindings {
            if binding.when.is_some() || !map.registered.contains(&binding.command) {
                continue;
            }
            match &binding.shortcut {
                Shortcut::Direct(combo) => {
                    if NativeDirectCombo::from((combo, text_entry)).0 {
                        keys.insert(NativeKeyFromCombo::from(combo).0);
                    }
                }
                Shortcut::Chord(prefix, _) => {
                    if !text_entry {
                        keys.insert(NativeKeyFromCombo::from(prefix).0);
                    }
                }
            }
        }
        for (_, key, consumes, _) in &claims {
            if consumes {
                keys.insert(*key);
            }
        }
        for (_, key, _, passes) in &claims {
            if passes {
                keys.remove(key);
            }
        }
        masks.write(KeyboardSuppression {
            stream,
            keys,
            all_keys: chord.prefix.is_some() || !captures.is_empty(),
        });
    }
}

fn release_capture(
    mut inputs: PopulatedMessageReader<NativeKeyInput>,
    captures: Query<Entity, With<NativeKeyCapture>>,
    mut commands: Commands,
) {
    if !inputs.read().any(|input| {
        input.captured
            && input.key == Some(KeyCode::Tab)
            && !input.modifiers.ctrl
            && !input.modifiers.alt
            && !input.modifiers.super_key
    }) {
        return;
    }
    for capture in &captures {
        commands.entity(capture).remove::<NativeKeyCapture>();
    }
}
