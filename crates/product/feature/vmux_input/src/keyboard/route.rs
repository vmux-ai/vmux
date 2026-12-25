use super::{
    KeyboardEffect, KeyboardPress, KeyboardPublishSet, KeyboardRouteSet, KeyboardStream,
    KeyboardSuppression,
};
use crate::{
    ConsumesNativeKey, KeyboardContext, KeyboardContextSet, NativeKey, NativeKeyCapture,
    NativeKeyClaimSet, NativeKeyInput, NativeKeyInputSet, PassesNativeKey,
};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use vmux_api::input::KeyModifiers;
use vmux_ecs::team::User;
use vmux_ecs::{Active, DomainSet, PipelinePlugin, TuiWindow};
use vmux_feature::command::{ChordLookup, CommandInvocation, KeyCombo, Keymap, Shortcut};

pub(super) struct KeyboardRoutePlugin;

impl Plugin for KeyboardRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_systems(
                Update,
                (reset_stale_chords, route)
                    .chain()
                    .in_set(KeyboardRouteSet)
                    .in_set(DomainSet::Command)
                    .after(KeyboardContextSet)
                    .after(NativeKeyClaimSet)
                    .before(NativeKeyInputSet),
            )
            .add_systems(PostUpdate, release_capture)
            .add_systems(Last, publish_suppression.in_set(KeyboardPublishSet));
    }
}

#[derive(Component, Default)]
pub(super) struct NativeChord {
    prefix: Option<NativePrefix>,
    focused_window: Option<Entity>,
}

struct NativePrefix {
    key: NativeKey,
    accepted_at: Instant,
    repeating: bool,
}

#[derive(SystemParam)]
struct Sequences<'w, 's> {
    streams:
        Query<'w, 's, (Entity, &'static ChildOf, &'static mut NativeChord), With<KeyboardStream>>,
    maps: Query<'w, 's, Ref<'static, Keymap>>,
}

impl Sequences<'_, '_> {
    fn match_command(
        chord: &mut NativeChord,
        map: &Keymap,
        combo: KeyCombo,
        now: Instant,
        text_entry: bool,
    ) -> (bool, Option<String>) {
        if chord.prefix.as_ref().is_some_and(|prefix| {
            let timeout = if prefix.repeating {
                map.repeat_timeout_ms
            } else {
                map.chord_timeout_ms
            };
            now.saturating_duration_since(prefix.accepted_at) > Duration::from_millis(timeout)
        }) {
            chord.prefix = None;
        }
        if let Some(prefix) = chord.prefix.take()
            && let Some(result) = Self::match_chord_suffix(chord, map, prefix, combo, now)
        {
            return result;
        }
        if let Some(command) = map.direct(&combo) {
            if NativeDirectCombo::from((&combo, text_entry)).0 {
                return (true, Some(command));
            }
            return (false, None);
        }
        if !text_entry && map.has_chord_prefix(&combo) {
            chord.prefix = Some(NativePrefix {
                key: NativeKey {
                    key: combo.key,
                    modifiers: KeyModifiers {
                        ctrl: combo.modifiers.ctrl,
                        alt: combo.modifiers.alt,
                        shift: combo.modifiers.shift,
                        super_key: combo.modifiers.super_key,
                    },
                },
                accepted_at: now,
                repeating: false,
            });
            return (true, None);
        }
        (false, None)
    }

    fn match_chord_suffix(
        chord: &mut NativeChord,
        map: &Keymap,
        prefix: NativePrefix,
        combo: KeyCombo,
        now: Instant,
    ) -> Option<(bool, Option<String>)> {
        if combo.is_bare_escape() {
            return Some((true, None));
        }
        let prefix_combo = KeyCombo::from(prefix.key);
        if prefix.repeating {
            if combo == prefix_combo {
                chord.prefix = Some(NativePrefix {
                    key: prefix.key,
                    accepted_at: now,
                    repeating: false,
                });
                return Some((true, None));
            }
            if let Some(matched) = ChordLookup::from((map, prefix_combo, combo)).0
                && matched.repeatable
                && map.repeat_timeout_ms > 0
            {
                chord.prefix = Some(NativePrefix {
                    key: prefix.key,
                    accepted_at: now,
                    repeating: true,
                });
                return Some((true, Some(matched.command)));
            }
            return None;
        }
        if let Some(matched) = ChordLookup::from((map, prefix_combo, combo)).0 {
            if matched.repeatable && map.repeat_timeout_ms > 0 {
                chord.prefix = Some(NativePrefix {
                    key: prefix.key,
                    accepted_at: now,
                    repeating: true,
                });
            }
            return Some((true, Some(matched.command)));
        }
        None
    }
}

#[derive(SystemParam)]
struct RoutingOutput<'w, 's> {
    inputs: MessageWriter<'w, NativeKeyInput>,
    invocations: MessageWriter<'w, CommandInvocation>,
    effects: MessageWriter<'w, KeyboardEffect>,
    commands: Commands<'w, 's>,
}

impl RoutingOutput<'_, '_> {
    fn emit_effect(&mut self, stream: Entity, token: u64, forward: bool) {
        self.effects.write(KeyboardEffect {
            stream,
            token,
            forward,
        });
    }

    fn route_captured(&mut self, packet: &KeyboardPress, capture_active: &mut bool) -> bool {
        if packet.input.repeat {
            return false;
        }
        let mut input = packet.input.clone();
        input.captured = true;
        let release = input.key == Some(KeyCode::Tab)
            && !input.modifiers.ctrl
            && !input.modifiers.alt
            && !input.modifiers.super_key;
        self.inputs.write(input);
        if release {
            *capture_active = false;
        }
        release
    }

    fn route_unclaimed_key(
        &mut self,
        packet: &KeyboardPress,
        chord: &mut NativeChord,
        map: &Keymap,
        text_entry: bool,
        caller: Entity,
        routing: &Routing,
    ) -> bool {
        let Some(key) = packet.input.key else {
            chord.prefix = None;
            return true;
        };
        let (passed, feature) = routing.claim(&packet.input);
        if passed {
            chord.prefix = None;
            return true;
        }
        if let Some(claim) = feature {
            chord.prefix = None;
            let mut input = packet.input.clone();
            input.claim = Some(claim);
            self.inputs.write(input);
            return false;
        }
        let combo = KeyCombo::from(NativeKey {
            key,
            modifiers: packet.input.modifiers,
        });
        let (consumed, command) =
            Sequences::match_command(chord, map, combo, packet.observed_at, text_entry);
        if let Some(command) = command {
            self.invocations
                .write(CommandInvocation::new(caller, command));
        }
        !consumed
    }
}

#[derive(SystemParam)]
struct Routing<'w, 's> {
    windows: Query<'w, 's, (Entity, &'static Window), With<Active>>,
    tui_windows: Query<'w, 's, &'static Window, With<TuiWindow>>,
    contexts: Query<'w, 's, &'static KeyboardContext>,
    captures: Query<'w, 's, Entity, With<NativeKeyCapture>>,
    claims: Query<
        'w,
        's,
        (
            Entity,
            &'static NativeKey,
            Has<ConsumesNativeKey>,
            Has<PassesNativeKey>,
        ),
        With<Active>,
    >,
    user: Query<'w, 's, Entity, With<User>>,
}

impl Routing<'_, '_> {
    fn active_window(&self) -> (Option<Entity>, bool) {
        self.windows
            .iter()
            .next()
            .map_or((None, false), |(entity, window)| {
                (Some(entity), !window.focused)
            })
    }

    fn claim(&self, input: &NativeKeyInput) -> (bool, Option<Entity>) {
        let mut passed = false;
        let mut feature = None;
        for (entity, key, consumes, passes) in &self.claims {
            if Some(key.key) != input.key || key.modifiers != input.modifiers {
                continue;
            }
            passed |= passes;
            if consumes {
                feature = Some(entity);
            }
        }
        (passed, feature)
    }
}

fn reset_stale_chords(mut sequences: Sequences, routing: Routing) {
    let (focused, blurred) = routing.active_window();
    let text_entry = routing
        .contexts
        .single()
        .is_ok_and(|context| context.text_entry_owns_keys);
    let force_clear = blurred || text_entry || !routing.captures.is_empty();
    for (_, parent, mut chord) in &mut sequences.streams {
        let Ok(map) = sequences.maps.get(parent.parent()) else {
            continue;
        };
        if map.is_changed() || chord.focused_window != focused || force_clear {
            chord.prefix = None;
        }
        chord.focused_window = focused;
    }
}

fn route(
    mut packets: MessageReader<KeyboardPress>,
    mut sequences: Sequences,
    routing: Routing,
    mut output: RoutingOutput,
) {
    let (focused, _) = routing.active_window();
    let text_entry = routing
        .contexts
        .single()
        .is_ok_and(|context| context.text_entry_owns_keys);
    let caller = routing.user.single().unwrap_or(Entity::PLACEHOLDER);
    let mut capture_active = !routing.captures.is_empty();
    let Sequences { streams, maps } = &mut sequences;
    for packet in packets.read() {
        let default_forward = !packet.key_down || packet.stream == Entity::PLACEHOLDER;
        let Ok((stream, parent, mut chord)) = streams.get_mut(packet.stream) else {
            output.emit_effect(packet.stream, packet.token, default_forward);
            continue;
        };
        let Ok(map) = maps.get(parent.parent()) else {
            output.emit_effect(stream, packet.token, default_forward);
            continue;
        };
        if packet.overflowed {
            chord.prefix = None;
            capture_active = false;
            for capture in &routing.captures {
                output.commands.entity(capture).remove::<NativeKeyCapture>();
            }
            continue;
        }
        if packet
            .window
            .is_some_and(|window| routing.tui_windows.get(window).is_ok_and(|win| win.focused))
        {
            chord.prefix = None;
            output.emit_effect(stream, packet.token, true);
            continue;
        }
        if packet.window.is_some() && packet.window != focused {
            output.emit_effect(stream, packet.token, default_forward);
            continue;
        }
        let forward = if !packet.key_down {
            true
        } else if capture_active {
            chord.prefix = None;
            output.route_captured(packet, &mut capture_active)
        } else {
            output.route_unclaimed_key(packet, &mut chord, &map, text_entry, caller, &routing)
        };
        output.emit_effect(stream, packet.token, forward);
    }
}

fn publish_suppression(
    streams: Query<(Entity, &ChildOf, &NativeChord), With<KeyboardStream>>,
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
        for binding in map.bindings() {
            if binding.when.is_some() || !map.recognizes(&binding.command) {
                continue;
            }
            match &binding.shortcut {
                Shortcut::Direct(combo) => {
                    if NativeDirectCombo::from((combo, text_entry)).0 {
                        keys.insert(NativeKey {
                            key: combo.key,
                            modifiers: KeyModifiers {
                                ctrl: combo.modifiers.ctrl,
                                alt: combo.modifiers.alt,
                                shift: combo.modifiers.shift,
                                super_key: combo.modifiers.super_key,
                            },
                        });
                    }
                }
                Shortcut::Chord(prefix, _) => {
                    if !text_entry {
                        keys.insert(NativeKey {
                            key: prefix.key,
                            modifiers: KeyModifiers {
                                ctrl: prefix.modifiers.ctrl,
                                alt: prefix.modifiers.alt,
                                shift: prefix.modifiers.shift,
                                super_key: prefix.modifiers.super_key,
                            },
                        });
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

fn release_capture(
    mut inputs: MessageReader<NativeKeyInput>,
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
