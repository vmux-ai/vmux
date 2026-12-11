use super::{
    KeyboardEffect, KeyboardPress, KeyboardPublishSet, KeyboardRouteSet, KeyboardStream,
    KeyboardSuppression,
};
use crate::{
    ConsumesNativeKey, KeyboardContext, KeyboardContextSet, NativeKey, NativeKeyCapture,
    NativeKeyClaimSet, NativeKeyInput, NativeKeyInputSet, NativeKeyRelease, PassesNativeKey,
};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use vmux_api::input::KeyModifiers;
use vmux_command::{
    CommandInvocation, KeyCombo, Keymap, KeymapOps, Shortcut, WriteCommandRequests,
};
use vmux_ecs::Active;
use vmux_ecs::team::User;

pub(super) struct KeyboardRoutePlugin;

impl Plugin for KeyboardRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            route
                .in_set(KeyboardRouteSet)
                .in_set(WriteCommandRequests)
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
}

struct NativeChordMatcher<'a>(&'a mut NativeChord);

impl NativeChordMatcher<'_> {
    fn command(
        &mut self,
        map: &Keymap,
        combo: KeyCombo,
        now: Instant,
        text_entry: bool,
    ) -> (bool, Option<String>) {
        if self.0.prefix.as_ref().is_some_and(|prefix| {
            now.saturating_duration_since(prefix.accepted_at)
                > Duration::from_millis(map.chord_timeout_ms)
        }) {
            self.0.prefix = None;
        }
        if let Some(prefix) = self.0.prefix.take()
            && let Some(command) = KeymapOps(map).chord(&KeyCombo::from(prefix.key), &combo)
        {
            return (true, Some(command));
        }
        if let Some(command) = KeymapOps(map).direct(&combo) {
            if combo.modifiers.ctrl || combo.modifiers.alt || combo.modifiers.super_key {
                return (true, Some(command));
            }
            return (false, None);
        }
        if !text_entry && KeymapOps(map).has_chord_prefix(&combo) {
            self.0.prefix = Some(NativePrefix {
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
            });
            return (true, None);
        }
        (false, None)
    }
}

type NativeStreams<'w, 's> =
    Query<'w, 's, (Entity, &'static ChildOf, &'static mut NativeChord), With<KeyboardStream>>;
type NativeClaims<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static NativeKey,
        Has<ConsumesNativeKey>,
        Has<PassesNativeKey>,
    ),
    With<Active>,
>;

#[derive(SystemParam)]
struct Sequences<'w, 's> {
    streams: NativeStreams<'w, 's>,
    maps: Query<'w, 's, Ref<'static, Keymap>>,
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
}

#[derive(SystemParam)]
struct Routing<'w, 's> {
    windows: Query<'w, 's, Entity, (With<Window>, With<Active>)>,
    tui_windows: Query<'w, 's, &'static Window, With<vmux_ecs::TuiWindow>>,
    contexts: Query<'w, 's, &'static KeyboardContext>,
    captures: Query<'w, 's, Entity, With<NativeKeyCapture>>,
    claims: NativeClaims<'w, 's>,
    user: Query<'w, 's, Entity, With<User>>,
}

impl Routing<'_, '_> {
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

fn route(
    mut packets: MessageReader<KeyboardPress>,
    mut sequences: Sequences,
    routing: Routing,
    mut output: RoutingOutput,
) {
    let focused = routing.windows.iter().next();
    let text_entry = routing
        .contexts
        .single()
        .is_ok_and(|context| context.text_entry_owns_keys);
    let caller = routing.user.single().unwrap_or(Entity::PLACEHOLDER);
    let mut capture_active = !routing.captures.is_empty();
    for (_, parent, mut chord) in &mut sequences.streams {
        let Ok(map) = sequences.maps.get(parent.parent()) else {
            continue;
        };
        if map.is_changed() || chord.focused_window != focused || text_entry || capture_active {
            chord.prefix = None;
        }
        chord.focused_window = focused;
    }
    let Sequences { streams, maps } = &mut sequences;
    for packet in packets.read() {
        let mut forward = !packet.key_down || packet.stream == Entity::PLACEHOLDER;
        let Ok((stream, parent, mut chord)) = streams.get_mut(packet.stream) else {
            output.emit_effect(packet.stream, packet.token, forward);
            continue;
        };
        let Ok(map) = maps.get(parent.parent()) else {
            output.emit_effect(stream, packet.token, forward);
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
            output.emit_effect(stream, packet.token, forward);
            continue;
        }
        if !packet.key_down {
            forward = true;
        } else if capture_active {
            chord.prefix = None;
            if !packet.input.repeat {
                let mut input = packet.input.clone();
                input.captured = true;
                let release = NativeKeyRelease(&input).releases_capture();
                output.inputs.write(input);
                if release {
                    capture_active = false;
                }
                forward = release;
            }
        } else {
            forward = true;
            if let Some(key) = packet.input.key {
                let (passed, feature) = routing.claim(&packet.input);
                if passed {
                    chord.prefix = None;
                } else if let Some(claim) = feature {
                    chord.prefix = None;
                    let mut input = packet.input.clone();
                    input.claim = Some(claim);
                    output.inputs.write(input);
                    forward = false;
                } else {
                    let combo = KeyCombo::from(NativeKey {
                        key,
                        modifiers: packet.input.modifiers,
                    });
                    let (consumed, command) = NativeChordMatcher(&mut chord).command(
                        &map,
                        combo,
                        packet.observed_at,
                        text_entry,
                    );
                    if let Some(command) = command {
                        output
                            .invocations
                            .write(CommandInvocation::new(caller, command));
                    }
                    forward = !consumed;
                }
            } else {
                chord.prefix = None;
            }
        }
        output.emit_effect(stream, packet.token, forward);
    }
}

fn publish_suppression(
    streams: Query<(Entity, &ChildOf, &NativeChord), With<KeyboardStream>>,
    maps: Query<&Keymap>,
    contexts: Query<&KeyboardContext>,
    captures: Query<(), With<NativeKeyCapture>>,
    claims: NativeClaims,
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
        for binding in KeymapOps(map).bindings() {
            if binding.when.is_some() || !KeymapOps(map).recognizes(&binding.command) {
                continue;
            }
            match &binding.shortcut {
                Shortcut::Direct(combo) => {
                    if combo.modifiers.ctrl || combo.modifiers.alt || combo.modifiers.super_key {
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

fn release_capture(
    mut inputs: MessageReader<NativeKeyInput>,
    captures: Query<Entity, With<NativeKeyCapture>>,
    mut commands: Commands,
) {
    if !inputs
        .read()
        .any(|input| input.captured && NativeKeyRelease(input).releases_capture())
    {
        return;
    }
    for capture in &captures {
        commands.entity(capture).remove::<NativeKeyCapture>();
    }
}
