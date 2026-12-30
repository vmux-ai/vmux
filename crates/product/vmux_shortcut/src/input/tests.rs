use super::*;
use bevy_ecs::message::Messages;
use bevy_input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy_input::{ButtonInput, ButtonState};
use bevy_window::Window;
use std::time::Duration;
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_ecs::input::KeyboardContext;
use vmux_ecs::time::{Clock, TimePlugin};
use vmux_manifest::command::{CommandInvocation, CommandRuntimePlugin, Keymap};
use vmux_manifest::manifest::FeatureManifest;
use vmux_manifest::settings::SettingsSection;

use crate::settings::{KeyComboDef, ShortcutBindingConfig, ShortcutDef, ShortcutSettings};

struct ShortcutFixture;

impl ShortcutFixture {
    fn app(settings: Option<ShortcutSettings>) -> App {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            TimePlugin,
            vmux_ecs::UiIpcPlugin,
            AgentRequestDispatchPlugin,
            vmux_manifest::RegistryPlugin,
            CommandRuntimePlugin,
            ShortcutInputPlugin,
        ))
        .insert_resource(ButtonInput::<KeyCode>::default());
        for source in [
            include_str!("../../../vmux_layout/src/vmux.ron"),
            include_str!("../../../vmux_space/src/vmux.ron"),
        ] {
            app.world_mut().spawn(FeatureManifest::parse(source));
        }
        if let Some(settings) = settings {
            settings.set_in(app.world_mut());
        }
        app.update();
        app
    }

    fn invocations(app: &mut App) -> Vec<String> {
        app.world_mut()
            .resource_mut::<Messages<CommandInvocation>>()
            .drain()
            .map(|invocation| invocation.id)
            .collect()
    }

    fn settings_with_leader(key: &str) -> ShortcutSettings {
        ShortcutSettings {
            leader: KeyComboDef {
                key: key.to_string(),
                ctrl: true,
                shift: false,
                alt: false,
                super_key: false,
            },
            ..Default::default()
        }
    }

    fn split_settings_with_leader(key: &str) -> ShortcutSettings {
        let mut settings = Self::settings_with_leader(key);
        settings.bindings.push(ShortcutBindingConfig {
            command: "split_v".into(),
            binding: ShortcutDef::Leader(KeyComboDef {
                key: "%".into(),
                ctrl: false,
                shift: false,
                alt: false,
                super_key: false,
            }),
            when: None,
            repeatable: false,
        });
        settings.bindings.push(ShortcutBindingConfig {
            command: "split_h".into(),
            binding: ShortcutDef::Leader(KeyComboDef {
                key: "\"".into(),
                ctrl: false,
                shift: false,
                alt: false,
                super_key: false,
            }),
            when: None,
            repeatable: false,
        });
        settings
    }

    fn current_settings_with_leader(key: &str) -> ShortcutSettings {
        let mut settings = Self::split_settings_with_leader(key);
        settings.bindings.push(ShortcutBindingConfig {
            command: "toggle_pane".into(),
            binding: ShortcutDef::Leader(KeyComboDef {
                key: "o".into(),
                ctrl: false,
                shift: false,
                alt: false,
                super_key: false,
            }),
            when: None,
            repeatable: false,
        });
        settings.bindings.push(ShortcutBindingConfig {
            command: "close_pane".into(),
            binding: ShortcutDef::Leader(KeyComboDef {
                key: "x".into(),
                ctrl: false,
                shift: false,
                alt: false,
                super_key: false,
            }),
            when: None,
            repeatable: false,
        });
        settings
    }

    fn tab_settings_with_leader(key: &str) -> ShortcutSettings {
        let mut settings = Self::settings_with_leader(key);
        for (command, second) in [
            ("open_in_new_tab", "c"),
            ("next_tab", "n"),
            ("prev_tab", "p"),
        ] {
            settings.bindings.push(ShortcutBindingConfig {
                command: command.into(),
                binding: ShortcutDef::Leader(KeyComboDef {
                    key: second.into(),
                    ctrl: false,
                    shift: false,
                    alt: false,
                    super_key: false,
                }),
                when: None,
                repeatable: false,
            });
        }
        settings
    }

    fn press(app: &mut App, key: KeyCode) {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
    }

    fn release(app: &mut App, key: KeyCode) {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(key);
    }

    fn clear_input_frame(app: &mut App) {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
    }
}

#[test]
fn fallback_prefix_does_not_survive_keymap_removal_and_reattachment() {
    let mut app = ShortcutFixture::app(None);
    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::clear_input_frame(&mut app);
    let (owner, map) = {
        let world = app.world_mut();
        let mut maps = world.query::<(Entity, &Keymap)>();
        let (entity, map) = maps.single(world).unwrap();
        (entity, map.clone())
    };
    app.world_mut().entity_mut(owner).remove::<Keymap>();
    app.world_mut().entity_mut(owner).insert(map);
    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();
    assert!(ShortcutFixture::invocations(&mut app).is_empty());
}

#[test]
fn fallback_prefix_does_not_cross_window_focus_changes() {
    let mut app = ShortcutFixture::app(None);
    let first = app
        .world_mut()
        .spawn((Window::default(), vmux_ecs::Active))
        .id();
    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::clear_input_frame(&mut app);
    app.world_mut()
        .entity_mut(first)
        .remove::<vmux_ecs::Active>();
    app.world_mut().spawn((Window::default(), vmux_ecs::Active));
    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();
    assert!(ShortcutFixture::invocations(&mut app).is_empty());
}

#[test]
fn fallback_text_entry_does_not_open_a_leader_chord() {
    let mut app = ShortcutFixture::app(None);
    app.world_mut().spawn(KeyboardContext {
        text_entry_owns_keys: true,
        ..Default::default()
    });
    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::clear_input_frame(&mut app);
    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();
    assert!(ShortcutFixture::invocations(&mut app).is_empty());
}

#[test]
fn leader_h_emits_select_pane_left() {
    let mut app = ShortcutFixture::app(None);

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::clear_input_frame(&mut app);
    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["select_pane_left"]);
}

#[test]
fn leader_l_emits_select_pane_right() {
    let mut app = ShortcutFixture::app(None);

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::clear_input_frame(&mut app);
    ShortcutFixture::press(&mut app, KeyCode::KeyL);
    app.update();

    assert_eq!(
        ShortcutFixture::invocations(&mut app),
        ["select_pane_right"]
    );
}

#[test]
fn leader_j_emits_select_pane_down() {
    let mut app = ShortcutFixture::app(None);

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::clear_input_frame(&mut app);
    ShortcutFixture::press(&mut app, KeyCode::KeyJ);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["select_pane_down"]);
}

#[test]
fn leader_k_emits_select_pane_up() {
    let mut app = ShortcutFixture::app(None);

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::clear_input_frame(&mut app);
    ShortcutFixture::press(&mut app, KeyCode::KeyK);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["select_pane_up"]);
}

#[test]
fn leader_s_emits_space_open_command() {
    let mut app = ShortcutFixture::app(None);

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::clear_input_frame(&mut app);
    ShortcutFixture::press(&mut app, KeyCode::KeyS);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["space_open"]);
}

#[test]
fn leader_chord_emits_when_prefix_and_key_arrive_in_same_frame() {
    let mut app = ShortcutFixture::app(None);

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    ShortcutFixture::press(&mut app, KeyCode::KeyS);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["space_open"]);
}

#[test]
fn leader_chord_emits_when_prefix_is_released_before_same_frame_update() {
    let mut app = ShortcutFixture::app(None);

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyS);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["space_open"]);
}

#[test]
fn default_tmux_rotate_and_mirror_chords_emit_commands() {
    for (key, expected) in [
        (KeyCode::KeyR, "rotate_forward"),
        (KeyCode::KeyM, "mirror_panes"),
    ] {
        let mut app = ShortcutFixture::app(None);
        ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
        ShortcutFixture::press(&mut app, KeyCode::KeyB);
        app.update();

        ShortcutFixture::release(&mut app, KeyCode::KeyB);
        ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
        ShortcutFixture::clear_input_frame(&mut app);
        ShortcutFixture::press(&mut app, key);
        app.update();

        assert_eq!(ShortcutFixture::invocations(&mut app), [expected]);
    }
}

#[test]
fn configured_leader_s_survives_prefix_release_frame() {
    let mut app = ShortcutFixture::app(Some(ShortcutFixture::settings_with_leader("b")));

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::KeyS);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["space_open"]);
}

#[test]
fn configured_split_v_legacy_binding_emits_right_split() {
    let mut app = ShortcutFixture::app(Some(ShortcutFixture::split_settings_with_leader("b")));

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::ShiftLeft);
    ShortcutFixture::press(&mut app, KeyCode::Digit5);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["split_v"]);
}

#[test]
fn configured_leader_x_overrides_the_default_stack_close() {
    let mut app = ShortcutFixture::app(Some(ShortcutFixture::current_settings_with_leader("b")));

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::KeyX);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["close_pane"]);
}

#[test]
fn configured_split_h_legacy_binding_emits_bottom_split() {
    let mut app = ShortcutFixture::app(Some(ShortcutFixture::split_settings_with_leader("b")));

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::ShiftLeft);
    ShortcutFixture::press(&mut app, KeyCode::Quote);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["split_h"]);
}

#[test]
fn leader_n_emits_tab_next() {
    let mut app = ShortcutFixture::app(Some(ShortcutFixture::tab_settings_with_leader("b")));

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::KeyN);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["next_tab"]);
}

#[test]
fn leader_p_emits_tab_previous() {
    let mut app = ShortcutFixture::app(Some(ShortcutFixture::tab_settings_with_leader("b")));

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::KeyP);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["prev_tab"]);
}

#[test]
fn leader_c_emits_open_in_new_tab() {
    let mut app = ShortcutFixture::app(Some(ShortcutFixture::tab_settings_with_leader("b")));

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::KeyC);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["open_in_new_tab"]);
}

#[test]
fn large_chord_timeout_ms_does_not_panic_on_prefix() {
    let mut settings = ShortcutFixture::settings_with_leader("b");
    settings.chord_timeout_ms = u64::MAX;
    let mut app = ShortcutFixture::app(Some(settings));

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::KeyS);
    app.update();

    assert_eq!(ShortcutFixture::invocations(&mut app), ["space_open"]);
}

#[test]
fn repeatable_chord_stays_armed_for_repeated_keys_and_os_key_repeat() {
    let mut app = ShortcutFixture::app(Some(ShortcutFixture::settings_with_leader("b")));
    app.add_message::<KeyboardInput>();

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::ArrowLeft);
    app.update();
    assert_eq!(ShortcutFixture::invocations(&mut app), ["select_pane_left"]);
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::ArrowRight);
    app.update();
    assert_eq!(
        ShortcutFixture::invocations(&mut app),
        ["select_pane_right"]
    );
    ShortcutFixture::clear_input_frame(&mut app);

    app.world_mut()
        .resource_mut::<Messages<KeyboardInput>>()
        .write(KeyboardInput {
            key_code: KeyCode::ArrowRight,
            logical_key: Key::ArrowRight,
            state: ButtonState::Pressed,
            text: None,
            repeat: true,
            window: Entity::PLACEHOLDER,
        });
    app.update();
    assert_eq!(
        ShortcutFixture::invocations(&mut app),
        ["select_pane_right"]
    );
}

#[test]
fn repeat_window_cancels_on_escape_non_repeatable_key_blur_and_timeout() {
    let mut settings = ShortcutFixture::settings_with_leader("b");
    settings.repeat_timeout_ms = 200;
    let mut app = ShortcutFixture::app(Some(settings));
    let start = Instant::now();
    app.insert_resource(Clock::fake_at(start, 0));
    let window = app
        .world_mut()
        .spawn((Window::default(), vmux_ecs::Active))
        .id();

    let arm_repeat = |app: &mut App| {
        ShortcutFixture::press(app, KeyCode::ControlLeft);
        ShortcutFixture::press(app, KeyCode::KeyB);
        app.update();
        ShortcutFixture::clear_input_frame(app);
        ShortcutFixture::release(app, KeyCode::KeyB);
        ShortcutFixture::release(app, KeyCode::ControlLeft);
        app.update();
        ShortcutFixture::clear_input_frame(app);
        ShortcutFixture::press(app, KeyCode::KeyH);
        app.update();
        assert_eq!(ShortcutFixture::invocations(app), ["select_pane_left"]);
        ShortcutFixture::release(app, KeyCode::KeyH);
        ShortcutFixture::clear_input_frame(app);
    };

    arm_repeat(&mut app);
    ShortcutFixture::press(&mut app, KeyCode::Escape);
    app.update();
    ShortcutFixture::release(&mut app, KeyCode::Escape);
    ShortcutFixture::clear_input_frame(&mut app);
    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();
    assert!(ShortcutFixture::invocations(&mut app).is_empty());
    ShortcutFixture::release(&mut app, KeyCode::KeyH);
    ShortcutFixture::clear_input_frame(&mut app);

    arm_repeat(&mut app);
    ShortcutFixture::press(&mut app, KeyCode::KeyX);
    app.update();
    assert!(
        ShortcutFixture::invocations(&mut app).is_empty(),
        "non-repeatable chord key must cancel repeat instead of closing pane"
    );
    ShortcutFixture::release(&mut app, KeyCode::KeyX);
    ShortcutFixture::clear_input_frame(&mut app);

    arm_repeat(&mut app);
    app.world_mut().get_mut::<Window>(window).unwrap().focused = false;
    app.update();
    app.world_mut().get_mut::<Window>(window).unwrap().focused = true;
    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();
    assert!(ShortcutFixture::invocations(&mut app).is_empty());
    ShortcutFixture::release(&mut app, KeyCode::KeyH);
    ShortcutFixture::clear_input_frame(&mut app);

    arm_repeat(&mut app);
    app.insert_resource(Clock::fake_at(start + Duration::from_millis(250), 250));
    app.update();
    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();
    assert!(ShortcutFixture::invocations(&mut app).is_empty());
}

#[test]
fn unbind_tombstone_disables_default_shortcut_binding() {
    let mut settings = ShortcutFixture::settings_with_leader("b");
    settings.bindings.push(ShortcutBindingConfig {
        command: "close_pane".into(),
        binding: ShortcutDef::Unbind,
        when: None,
        repeatable: false,
    });
    let mut app = ShortcutFixture::app(Some(settings));

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::KeyX);
    app.update();

    assert!(ShortcutFixture::invocations(&mut app).is_empty());
}

#[test]
fn repeat_window_cancels_when_non_matching_key_shares_frame_with_repeatable_key() {
    let mut app = ShortcutFixture::app(Some(ShortcutFixture::settings_with_leader("b")));

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    app.update();
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();
    assert_eq!(ShortcutFixture::invocations(&mut app), ["select_pane_left"]);
    ShortcutFixture::release(&mut app, KeyCode::KeyH);
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::KeyQ);
    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();
    assert!(
        ShortcutFixture::invocations(&mut app).is_empty(),
        "non-matching key in the same frame must cancel repeat instead of dispatching repeatable key"
    );
    ShortcutFixture::release(&mut app, KeyCode::KeyQ);
    ShortcutFixture::release(&mut app, KeyCode::KeyH);
    ShortcutFixture::clear_input_frame(&mut app);

    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();
    assert!(ShortcutFixture::invocations(&mut app).is_empty());
}
