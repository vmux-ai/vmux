use super::*;
use crate::{
    BypassKeymap, ConsumesNativeKey, ExitFullscreenShortcut, HideWindowsShortcut, KeyboardContext,
    NativeKeyCapture, PassesNativeKey,
};
use bevy_ecs::message::Messages;
use bevy_input::keyboard::KeyCode;
use bevy_window::prelude::*;
use std::time::Duration;
use vmux_api::input::KeyModifiers;
use vmux_ecs::{Active, WindowFullscreen};
use vmux_manifest::command::{Binding, CommandInvocation, KeyCombo, Modifiers, Shortcut, Source};

struct Keyboard {
    app: App,
    keymap: Entity,
    window: Entity,
    stream: Entity,
    clock: Instant,
    next: u64,
}

impl Keyboard {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            KeyboardPlugin,
        ))
        .add_message::<CommandInvocation>();
        let window = app.world_mut().spawn((Window::default(), Active)).id();
        let mut map = Keymap::default();
        map.registered
            .extend(["left".to_string(), "bar".to_string()]);
        map.extend([
            (
                Source::Default,
                Binding {
                    shortcut: Shortcut::Chord(
                        Self::combo(KeyCode::KeyB, true, false),
                        Self::combo(KeyCode::KeyH, false, false),
                    ),
                    command: "left".into(),
                    when: None,
                    repeatable: false,
                },
            ),
            (
                Source::Default,
                Binding {
                    shortcut: Shortcut::Direct(Self::combo(KeyCode::KeyK, false, true)),
                    command: "bar".into(),
                    when: None,
                    repeatable: false,
                },
            ),
        ]);
        let keymap = app.world_mut().spawn(map).id();
        app.update();
        let stream = {
            let world = app.world_mut();
            let mut streams = world.query_filtered::<Entity, With<KeyboardStream>>();
            streams.single(world).unwrap()
        };
        Self {
            app,
            keymap,
            window,
            stream,
            clock: Instant::now(),
            next: 0,
        }
    }

    fn combo(key: KeyCode, ctrl: bool, super_key: bool) -> KeyCombo {
        KeyCombo {
            key,
            modifiers: Modifiers {
                ctrl,
                super_key,
                ..Default::default()
            },
        }
    }

    fn press(&mut self, combo: KeyCombo, at_ms: u64) {
        self.next += 1;
        self.app
            .world_mut()
            .resource_mut::<Messages<KeyboardPress>>()
            .write(KeyboardPress {
                stream: self.stream,
                token: self.next,
                key_down: true,
                window: Some(self.window),
                observed_at: self.clock + Duration::from_millis(at_ms),
                overflowed: false,
                input: NativeKeyInput {
                    key: Some(combo.key),
                    native_code: 0,
                    text: String::new(),
                    modifiers: KeyModifiers {
                        ctrl: combo.modifiers.ctrl,
                        alt: combo.modifiers.alt,
                        shift: combo.modifiers.shift,
                        super_key: combo.modifiers.super_key,
                    },
                    repeat: false,
                    captured: false,
                    claim: None,
                    pressed_at_ms: at_ms as i64,
                },
            });
    }

    fn update(&mut self) -> (Vec<String>, Vec<bool>, Vec<NativeKeyInput>) {
        self.app.update();
        let world = self.app.world_mut();
        let commands = world
            .resource_mut::<Messages<CommandInvocation>>()
            .drain()
            .map(|input| input.id)
            .collect();
        let effects = world
            .resource_mut::<Messages<KeyboardEffect>>()
            .drain()
            .map(|effect| effect.forward)
            .collect();
        let inputs = world
            .resource_mut::<Messages<NativeKeyInput>>()
            .drain()
            .collect();
        (commands, effects, inputs)
    }
}

#[test]
fn native_key_release_is_forwarded_without_advancing_capture() {
    let mut keyboard = Keyboard::new();
    let capture = keyboard.app.world_mut().spawn(NativeKeyCapture).id();
    keyboard.press(Keyboard::combo(KeyCode::KeyK, false, true), 0);
    let mut packet = keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardPress>>()
        .drain()
        .next()
        .unwrap();
    packet.key_down = false;
    keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardPress>>()
        .write(packet);
    let (commands, effects, inputs) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [true]);
    assert!(inputs.is_empty());
    assert!(
        keyboard
            .app
            .world()
            .get::<NativeKeyCapture>(capture)
            .is_some()
    );
}

#[test]
fn native_retired_stream_releases_and_unclaimed_input_drain_without_commands() {
    let mut keyboard = Keyboard::new();
    keyboard
        .app
        .world_mut()
        .entity_mut(keyboard.keymap)
        .remove::<Keymap>();
    keyboard.press(Keyboard::combo(KeyCode::KeyK, false, true), 0);
    let mut packet = keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardPress>>()
        .drain()
        .next()
        .unwrap();
    packet.key_down = false;
    let mut unclaimed = packet.clone();
    unclaimed.key_down = true;
    unclaimed.stream = Entity::PLACEHOLDER;
    unclaimed.token += 1;
    keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardPress>>()
        .write_batch([packet, unclaimed]);
    let (commands, effects, inputs) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [true, true]);
    assert!(inputs.is_empty());
}

#[test]
fn native_chord_consumes_a_prefix_and_routes_one_command() {
    let mut keyboard = Keyboard::new();
    keyboard.press(Keyboard::combo(KeyCode::KeyB, true, false), 0);
    assert_eq!(keyboard.update().1, [false]);
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 20);
    let (commands, effects, _) = keyboard.update();
    assert_eq!(commands, ["left"]);
    assert_eq!(effects, [false]);
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 30);
    let (commands, effects, _) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [true]);
}

#[test]
fn native_chord_preserves_order_when_both_keys_arrive_in_one_update() {
    let mut keyboard = Keyboard::new();
    keyboard.press(Keyboard::combo(KeyCode::KeyB, true, false), 0);
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 20);
    let (commands, effects, _) = keyboard.update();
    assert_eq!(commands, ["left"]);
    assert_eq!(effects, [false, false]);
}

#[test]
fn native_chord_expiry_returns_the_second_key_to_its_native_window() {
    let mut keyboard = Keyboard::new();
    keyboard.press(Keyboard::combo(KeyCode::KeyB, true, false), 0);
    keyboard.update();
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 2_000);
    let (commands, effects, _) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [true]);
}

#[test]
fn capture_releases_on_tab_before_the_next_input_in_the_batch() {
    let mut keyboard = Keyboard::new();
    let capture = keyboard.app.world_mut().spawn(NativeKeyCapture).id();
    keyboard.press(Keyboard::combo(KeyCode::KeyB, true, false), 0);
    let (commands, effects, inputs) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [false]);
    assert!(inputs[0].captured);
    let hint = keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardSuppression>>()
        .drain()
        .last()
        .unwrap();
    assert!(hint.all_keys);
    keyboard.press(Keyboard::combo(KeyCode::Tab, false, false), 10);
    keyboard.press(Keyboard::combo(KeyCode::KeyK, false, true), 20);
    let (commands, effects, inputs) = keyboard.update();
    assert_eq!(commands, ["bar"]);
    assert_eq!(effects, [true, false]);
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].key, Some(KeyCode::Tab));
    assert!(
        !inputs[0].modifiers.ctrl && !inputs[0].modifiers.alt && !inputs[0].modifiers.super_key
    );
    assert!(
        keyboard
            .app
            .world()
            .get::<NativeKeyCapture>(capture)
            .is_none()
    );
    let hint = keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardSuppression>>()
        .drain()
        .last()
        .unwrap();
    assert!(!hint.all_keys);
}

#[test]
fn native_chord_does_not_cross_window_focus_changes() {
    let mut keyboard = Keyboard::new();
    keyboard.press(Keyboard::combo(KeyCode::KeyB, true, false), 0);
    keyboard.update();
    keyboard
        .app
        .world_mut()
        .entity_mut(keyboard.window)
        .remove::<Active>();
    keyboard.window = keyboard
        .app
        .world_mut()
        .spawn((Window::default(), Active))
        .id();
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 20);
    let (commands, effects, _) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [true]);
}

#[test]
fn native_input_from_a_retired_window_cannot_target_the_new_focus() {
    let mut keyboard = Keyboard::new();
    keyboard
        .app
        .world_mut()
        .entity_mut(keyboard.window)
        .remove::<Active>();
    keyboard.app.world_mut().spawn((Window::default(), Active));
    keyboard.press(Keyboard::combo(KeyCode::KeyK, false, true), 0);
    let (commands, effects, _) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [false]);
}

#[test]
fn focused_bypass_keymap_window_forwards_desktop_shortcuts() {
    let mut keyboard = Keyboard::new();
    keyboard
        .app
        .world_mut()
        .entity_mut(keyboard.window)
        .remove::<Active>()
        .insert((
            Window {
                focused: true,
                ..Default::default()
            },
            BypassKeymap,
        ));
    keyboard.app.world_mut().spawn((Window::default(), Active));
    keyboard.press(Keyboard::combo(KeyCode::KeyK, false, true), 0);
    let (commands, effects, _) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [true]);
}

#[test]
fn native_input_cannot_reuse_a_removed_keymap_stream() {
    let mut keyboard = Keyboard::new();
    keyboard.press(Keyboard::combo(KeyCode::KeyB, true, false), 0);
    keyboard.update();
    let map = keyboard
        .app
        .world()
        .get::<Keymap>(keyboard.keymap)
        .unwrap()
        .clone();
    keyboard
        .app
        .world_mut()
        .entity_mut(keyboard.keymap)
        .remove::<Keymap>();
    keyboard
        .app
        .world_mut()
        .entity_mut(keyboard.keymap)
        .insert(map);
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 20);
    keyboard.app.update();
    let world = keyboard.app.world_mut();
    assert!(
        world
            .resource_mut::<Messages<CommandInvocation>>()
            .drain()
            .next()
            .is_none()
    );
    let effects: Vec<_> = world
        .resource_mut::<Messages<KeyboardEffect>>()
        .drain()
        .collect();
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].stream, keyboard.stream);
    assert_eq!(effects[0].token, keyboard.next);
    assert!(!effects[0].forward);
}

#[test]
fn text_entry_keeps_leaders_but_native_command_shortcuts_still_route() {
    let mut keyboard = Keyboard::new();
    keyboard.app.world_mut().spawn(KeyboardContext {
        text_entry_owns_keys: true,
        ..Default::default()
    });
    keyboard.press(Keyboard::combo(KeyCode::KeyB, true, false), 0);
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 20);
    keyboard.press(Keyboard::combo(KeyCode::KeyK, false, true), 30);
    let (commands, effects, _) = keyboard.update();
    assert_eq!(commands, ["bar"]);
    assert_eq!(effects, [true, true, false]);
}

#[test]
fn native_pass_claims_win_without_publishing_a_feature_key() {
    let mut keyboard = Keyboard::new();
    let key = NativeKey {
        key: KeyCode::KeyH,
        modifiers: KeyModifiers::default(),
    };
    keyboard
        .app
        .world_mut()
        .spawn((key, ConsumesNativeKey, Active));
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 0);
    let (commands, effects, inputs) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [false]);
    assert!(inputs[0].claim.is_some());
    let hint = keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardSuppression>>()
        .drain()
        .last()
        .unwrap();
    assert_eq!(hint.stream, keyboard.stream);
    assert!(hint.keys.contains(&key));
    keyboard
        .app
        .world_mut()
        .spawn((key, PassesNativeKey, Active));
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 20);
    let (commands, effects, inputs) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [true]);
    assert!(inputs.is_empty());
    let hint = keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardSuppression>>()
        .drain()
        .last()
        .unwrap();
    assert!(!hint.keys.contains(&key));
}

#[test]
fn native_capture_repeat_is_consumed_without_publishing_an_input() {
    let mut keyboard = Keyboard::new();
    keyboard.app.world_mut().spawn(NativeKeyCapture);
    keyboard.press(Keyboard::combo(KeyCode::KeyB, true, false), 0);
    let mut packet = keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardPress>>()
        .drain()
        .next()
        .unwrap();
    packet.input.repeat = true;
    keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardPress>>()
        .write(packet);
    let (commands, effects, inputs) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [false]);
    assert!(inputs.is_empty());
}

#[test]
fn native_overflow_cancels_the_prefix_before_a_later_suffix() {
    let mut keyboard = Keyboard::new();
    keyboard.press(Keyboard::combo(KeyCode::KeyB, true, false), 0);
    keyboard.update();
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 20);
    let mut packet = keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardPress>>()
        .drain()
        .next()
        .unwrap();
    packet.overflowed = true;
    keyboard
        .app
        .world_mut()
        .resource_mut::<Messages<KeyboardPress>>()
        .write(packet);
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 30);
    let (commands, effects, _) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [true]);
}

#[test]
fn fullscreen_escape_and_hide_double_tap_use_registered_feature_receivers() {
    let mut keyboard = Keyboard::new();
    keyboard
        .app
        .world_mut()
        .entity_mut(keyboard.window)
        .insert(WindowFullscreen(true));
    keyboard.press(Keyboard::combo(KeyCode::Escape, false, false), 0);
    keyboard.update();
    assert_eq!(
        keyboard
            .app
            .world_mut()
            .resource_mut::<Messages<ExitFullscreenShortcut>>()
            .drain()
            .count(),
        1
    );
    keyboard.press(Keyboard::combo(KeyCode::KeyQ, false, true), 1000);
    keyboard.update();
    assert_eq!(
        keyboard
            .app
            .world_mut()
            .resource_mut::<Messages<HideWindowsShortcut>>()
            .drain()
            .count(),
        0
    );
    keyboard.press(Keyboard::combo(KeyCode::KeyQ, false, true), 1200);
    keyboard.update();
    assert_eq!(
        keyboard
            .app
            .world_mut()
            .resource_mut::<Messages<HideWindowsShortcut>>()
            .drain()
            .count(),
        1
    );
}

#[test]
fn native_chord_and_repeat_prefix_clear_when_active_window_loses_focus() {
    let mut keyboard = Keyboard::new();
    let mut map = keyboard
        .app
        .world()
        .get::<Keymap>(keyboard.keymap)
        .unwrap()
        .clone();
    map.bindings[0].1.repeatable = true;
    keyboard
        .app
        .world_mut()
        .entity_mut(keyboard.keymap)
        .insert(map);
    keyboard.update();

    keyboard.press(Keyboard::combo(KeyCode::KeyB, true, false), 0);
    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 10);
    let (commands, effects, _) = keyboard.update();
    assert_eq!(commands, ["left"]);
    assert_eq!(effects, [false, false]);

    keyboard
        .app
        .world_mut()
        .get_mut::<Window>(keyboard.window)
        .unwrap()
        .focused = false;
    keyboard.update();
    keyboard
        .app
        .world_mut()
        .get_mut::<Window>(keyboard.window)
        .unwrap()
        .focused = true;

    keyboard.press(Keyboard::combo(KeyCode::KeyH, false, false), 20);
    let (commands, effects, _) = keyboard.update();
    assert!(commands.is_empty());
    assert_eq!(effects, [true]);
}

#[test]
fn keymap_override_supersedes_hardcoded_application_gestures_and_routes_function_keys() {
    let mut keyboard = Keyboard::new();
    keyboard
        .app
        .world_mut()
        .entity_mut(keyboard.window)
        .insert(WindowFullscreen(true));
    let mut map = keyboard
        .app
        .world()
        .get::<Keymap>(keyboard.keymap)
        .unwrap()
        .clone();
    map.registered.extend([
        "custom_quit".to_string(),
        "custom_escape".to_string(),
        "custom_refresh".to_string(),
    ]);
    map.extend([
        (
            Source::User,
            Binding {
                shortcut: Shortcut::Direct(Keyboard::combo(KeyCode::KeyQ, false, true)),
                command: "custom_quit".into(),
                when: None,
                repeatable: false,
            },
        ),
        (
            Source::User,
            Binding {
                shortcut: Shortcut::Direct(Keyboard::combo(KeyCode::Escape, false, false)),
                command: "custom_escape".into(),
                when: None,
                repeatable: false,
            },
        ),
        (
            Source::User,
            Binding {
                shortcut: Shortcut::Direct(Keyboard::combo(KeyCode::F5, false, false)),
                command: "custom_refresh".into(),
                when: None,
                repeatable: false,
            },
        ),
    ]);
    keyboard
        .app
        .world_mut()
        .entity_mut(keyboard.keymap)
        .insert(map);
    keyboard.update();

    keyboard.press(Keyboard::combo(KeyCode::KeyQ, false, true), 10);
    keyboard.press(Keyboard::combo(KeyCode::Escape, false, false), 20);
    keyboard.press(Keyboard::combo(KeyCode::F5, false, false), 30);
    let (commands, effects, _) = keyboard.update();

    assert_eq!(commands, ["custom_quit", "custom_escape", "custom_refresh"]);
    assert_eq!(effects, [false, false, false]);
    assert_eq!(
        keyboard
            .app
            .world_mut()
            .resource_mut::<Messages<HideWindowsShortcut>>()
            .drain()
            .count(),
        0
    );
    assert_eq!(
        keyboard
            .app
            .world_mut()
            .resource_mut::<Messages<ExitFullscreenShortcut>>()
            .drain()
            .count(),
        0
    );
}
