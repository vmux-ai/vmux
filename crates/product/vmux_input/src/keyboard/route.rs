use super::route_keymap::KeyboardKeymapPlugin;
use super::{KeyboardEffect, KeyboardPress, KeyboardRouteSet, KeyboardStream};
use crate::{
    ConsumesNativeKey, KeyboardContext, KeyboardContextSet, NativeKey, NativeKeyCapture,
    NativeKeyClaimSet, NativeKeyInput, NativeKeyInputSet, PassesNativeKey,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::prelude::*;
use bevy_window::prelude::*;
use std::time::Instant;
use vmux_api::input::KeyModifiers;
use vmux_contract::TuiWindow;
use vmux_ecs::{Active, DomainSet, PipelinePlugin};
use vmux_manifest::command::Keymap;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum RoutePhase {
    Route,
    Keymap,
}

pub(super) struct KeyboardRoutePlugin;

impl Plugin for KeyboardRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PipelinePlugin, KeyboardKeymapPlugin))
            .add_message::<RoutedPress>()
            .add_message::<UnclaimedPress>()
            .configure_sets(
                Update,
                (RoutePhase::Route, RoutePhase::Keymap)
                    .chain()
                    .in_set(KeyboardRouteSet)
                    .in_set(DomainSet::Command)
                    .after(KeyboardContextSet)
                    .after(NativeKeyClaimSet)
                    .before(NativeKeyInputSet),
            )
            .add_systems(
                Update,
                (reset_stale_chords, filter_presses, match_claims)
                    .chain()
                    .in_set(RoutePhase::Route),
            )
            .add_systems(
                Update,
                clear_overflow_captures
                    .after(filter_presses)
                    .in_set(RoutePhase::Route),
            );
    }
}

#[derive(Message)]
struct RoutedPress {
    stream: Entity,
    token: u64,
    input: NativeKeyInput,
    observed_at: Instant,
    clear_prefix_only: bool,
}

#[derive(Message)]
pub(super) struct UnclaimedPress {
    pub(super) stream: Entity,
    pub(super) token: u64,
    pub(super) key: KeyCode,
    pub(super) modifiers: KeyModifiers,
    pub(super) observed_at: Instant,
    pub(super) clear_prefix_only: bool,
}

#[derive(Component, Default)]
pub(super) struct NativeChord {
    pub(super) prefix: Option<NativePrefix>,
    focused_window: Option<Entity>,
}

pub(super) struct NativePrefix {
    pub(super) key: NativeKey,
    pub(super) accepted_at: Instant,
    pub(super) repeating: bool,
}

fn reset_stale_chords(
    mut streams: Populated<(Entity, &ChildOf, &mut NativeChord), With<KeyboardStream>>,
    maps: Query<Ref<Keymap>>,
    windows: Query<(Entity, &Window), With<Active>>,
    contexts: Query<&KeyboardContext>,
    captures: Query<(), With<NativeKeyCapture>>,
) {
    let (focused, blurred) = windows
        .iter()
        .next()
        .map_or((None, false), |(entity, window)| {
            (Some(entity), !window.focused)
        });
    let text_entry = contexts
        .single()
        .is_ok_and(|context| context.text_entry_owns_keys);
    let force_clear = blurred || text_entry || !captures.is_empty();
    for (_, parent, mut chord) in &mut streams {
        let Ok(map) = maps.get(parent.parent()) else {
            continue;
        };
        if map.is_changed() || chord.focused_window != focused || force_clear {
            chord.prefix = None;
        }
        chord.focused_window = focused;
    }
}

fn filter_presses(
    mut packets: PopulatedMessageReader<KeyboardPress>,
    streams: Query<(Entity, &ChildOf), With<KeyboardStream>>,
    maps: Query<(), With<Keymap>>,
    windows: Query<(Entity, &Window, Has<Active>, Has<TuiWindow>)>,
    captures: Query<(), With<NativeKeyCapture>>,
    mut inputs: MessageWriter<NativeKeyInput>,
    mut effects: MessageWriter<KeyboardEffect>,
    mut routed: MessageWriter<RoutedPress>,
) {
    let focused = windows
        .iter()
        .find_map(|(entity, _, active, _)| active.then_some(entity));
    let mut capture_active = !captures.is_empty();
    let mut emit_effect = |stream, token, forward| {
        effects.write(KeyboardEffect {
            stream,
            token,
            forward,
        });
    };
    let mut emit_routed = |stream, packet: &KeyboardPress, clear_prefix_only| {
        routed.write(RoutedPress {
            stream,
            token: packet.token,
            input: packet.input.clone(),
            observed_at: packet.observed_at,
            clear_prefix_only,
        });
    };
    for packet in packets.read() {
        let default_forward = !packet.key_down || packet.stream == Entity::PLACEHOLDER;
        let Ok((stream, parent)) = streams.get(packet.stream) else {
            emit_effect(packet.stream, packet.token, default_forward);
            continue;
        };
        if !maps.contains(parent.parent()) {
            emit_effect(stream, packet.token, default_forward);
            continue;
        }
        if packet.overflowed {
            capture_active = false;
            emit_routed(stream, packet, true);
            continue;
        }
        if packet.window.is_some_and(|w| {
            windows
                .get(w)
                .is_ok_and(|(_, win, _, tui)| tui && win.focused)
        }) {
            emit_routed(stream, packet, true);
            emit_effect(stream, packet.token, true);
            continue;
        }
        if packet.window.is_some() && packet.window != focused {
            emit_effect(stream, packet.token, default_forward);
            continue;
        }
        if !packet.key_down {
            emit_effect(stream, packet.token, true);
            continue;
        }
        if capture_active {
            emit_routed(stream, packet, true);
            let forward = if packet.input.repeat {
                false
            } else {
                let mut input = packet.input.clone();
                input.captured = true;
                let release = input.key == Some(KeyCode::Tab)
                    && !input.modifiers.ctrl
                    && !input.modifiers.alt
                    && !input.modifiers.super_key;
                inputs.write(input);
                if release {
                    capture_active = false;
                }
                release
            };
            emit_effect(stream, packet.token, forward);
            continue;
        }
        emit_routed(stream, packet, false);
    }
}

fn clear_overflow_captures(
    mut packets: PopulatedMessageReader<KeyboardPress>,
    captures: Query<Entity, With<NativeKeyCapture>>,
    mut commands: Commands,
) {
    if !packets.read().any(|packet| packet.overflowed) {
        return;
    }
    for capture in &captures {
        commands.entity(capture).remove::<NativeKeyCapture>();
    }
}

fn match_claims(
    mut presses: PopulatedMessageReader<RoutedPress>,
    claims: Query<
        (
            Entity,
            &NativeKey,
            Has<ConsumesNativeKey>,
            Has<PassesNativeKey>,
        ),
        With<Active>,
    >,
    mut inputs: MessageWriter<NativeKeyInput>,
    mut effects: MessageWriter<KeyboardEffect>,
    mut unclaimed: MessageWriter<UnclaimedPress>,
) {
    for press in presses.read() {
        if press.clear_prefix_only {
            unclaimed.write(UnclaimedPress {
                stream: press.stream,
                token: press.token,
                key: KeyCode::Escape,
                modifiers: press.input.modifiers,
                observed_at: press.observed_at,
                clear_prefix_only: true,
            });
            continue;
        }
        let Some(key) = press.input.key else {
            unclaimed.write(UnclaimedPress {
                stream: press.stream,
                token: press.token,
                key: KeyCode::Escape,
                modifiers: press.input.modifiers,
                observed_at: press.observed_at,
                clear_prefix_only: true,
            });
            effects.write(KeyboardEffect {
                stream: press.stream,
                token: press.token,
                forward: true,
            });
            continue;
        };
        let mut passed = false;
        let mut feature = None;
        for (entity, claim_key, consumes, passes) in &claims {
            if Some(claim_key.key) != press.input.key
                || claim_key.modifiers != press.input.modifiers
            {
                continue;
            }
            passed |= passes;
            if consumes {
                feature = Some(entity);
            }
        }
        if passed {
            unclaimed.write(UnclaimedPress {
                stream: press.stream,
                token: press.token,
                key,
                modifiers: press.input.modifiers,
                observed_at: press.observed_at,
                clear_prefix_only: true,
            });
            effects.write(KeyboardEffect {
                stream: press.stream,
                token: press.token,
                forward: true,
            });
            continue;
        }
        if let Some(claim) = feature {
            unclaimed.write(UnclaimedPress {
                stream: press.stream,
                token: press.token,
                key,
                modifiers: press.input.modifiers,
                observed_at: press.observed_at,
                clear_prefix_only: true,
            });
            let mut input = press.input.clone();
            input.claim = Some(claim);
            inputs.write(input);
            effects.write(KeyboardEffect {
                stream: press.stream,
                token: press.token,
                forward: false,
            });
            continue;
        }
        unclaimed.write(UnclaimedPress {
            stream: press.stream,
            token: press.token,
            key,
            modifiers: press.input.modifiers,
            observed_at: press.observed_at,
            clear_prefix_only: false,
        });
    }
}
