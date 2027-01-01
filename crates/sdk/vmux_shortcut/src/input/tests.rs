use std::time::{Duration, Instant};

use bevy_app::{App, TaskPoolPlugin};
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::Entity;
use bevy_input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy_input::{ButtonInput, ButtonState};
use bevy_window::Window;
use vmux_ecs::input::KeyboardContext;
use vmux_ecs::time::{Clock, TimePlugin};
use vmux_ecs::{Active, UiIpcPlugin};
use vmux_manifest::RegistryPlugin;
use vmux_manifest::command::{
    CommandDefinition, CommandInvocation, CommandRuntimePlugin, CommandShortcut, Keymap,
};
use vmux_manifest::settings::SettingsSection;

use super::{BypassKeymap, CommandCaller};
use crate::ShortcutPlugin;
use crate::settings::{BindingConfig, BindingDef, KeyComboDef, Settings};

struct ShortcutFixture;

impl ShortcutFixture {
    fn def(id: &str, name: &str, group: &str) -> CommandDefinition {
        CommandDefinition {
            id: id.into(),
            label: name.into(),
            group: group.into(),
            ..Default::default()
        }
    }

    fn chord_command(id: &str, name: &str, key: &str, repeatable: bool) -> CommandDefinition {
        let mut def = Self::def(id, name, "Layout");
        def.shortcuts.push(CommandShortcut {
            chord: true,
            key: key.to_string(),
            when: None,
            repeatable,
        });
        def
    }

    fn default_commands() -> Vec<CommandDefinition> {
        let mut select_left =
            Self::chord_command("select_pane_left", "Focus Left", "Ctrl+b, h", true);
        select_left.shortcuts.push(CommandShortcut {
            chord: true,
            key: "Ctrl+b, ArrowLeft".to_string(),
            when: None,
            repeatable: true,
        });
        let mut select_right =
            Self::chord_command("select_pane_right", "Focus Right", "Ctrl+b, l", true);
        select_right.shortcuts.push(CommandShortcut {
            chord: true,
            key: "Ctrl+b, ArrowRight".to_string(),
            when: None,
            repeatable: true,
        });
        vec![
            select_left,
            select_right,
            Self::chord_command("select_pane_down", "Focus Down", "Ctrl+b, j", true),
            Self::chord_command("select_pane_up", "Focus Up", "Ctrl+b, k", true),
            Self::chord_command("space_open", "Switch Space", "Ctrl+b, s", false),
            Self::chord_command("rotate_forward", "Rotate Forward", "Ctrl+b, r", false),
            Self::chord_command("mirror_panes", "Mirror Panes", "Ctrl+b, m", false),
            Self::chord_command("close_pane", "Close Pane", "Ctrl+b, x", false),
            Self::def("split_v", "Split Right", "Layout"),
            Self::def("split_h", "Split Down", "Layout"),
            Self::def("toggle_pane", "Next Pane", "Layout"),
            Self::def("open_in_new_tab", "Open in New Tab", "Layout"),
            Self::def("next_tab", "Next Tab", "Layout"),
            Self::def("prev_tab", "Previous Tab", "Layout"),
        ]
    }

    fn app(settings: Option<Settings>) -> App {
        let mut app = App::new();
        app.add_plugins((
            TaskPoolPlugin::default(),
            TimePlugin,
            UiIpcPlugin,
            RegistryPlugin,
            CommandRuntimePlugin,
            ShortcutPlugin::default(),
        ))
        .insert_resource(ButtonInput::<KeyCode>::default());
        for command in Self::default_commands() {
            app.world_mut().spawn(command);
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

    fn settings_with_leader(key: &str) -> Settings {
        Settings {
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

    fn split_settings_with_leader(key: &str) -> Settings {
        let mut settings = Self::settings_with_leader(key);
        settings.bindings.push(BindingConfig {
            command: "split_v".into(),
            binding: BindingDef::Leader(KeyComboDef {
                key: "%".into(),
                ctrl: false,
                shift: false,
                alt: false,
                super_key: false,
            }),
            when: None,
            repeatable: false,
        });
        settings.bindings.push(BindingConfig {
            command: "split_h".into(),
            binding: BindingDef::Leader(KeyComboDef {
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

    fn current_settings_with_leader(key: &str) -> Settings {
        let mut settings = Self::split_settings_with_leader(key);
        settings.bindings.push(BindingConfig {
            command: "toggle_pane".into(),
            binding: BindingDef::Leader(KeyComboDef {
                key: "o".into(),
                ctrl: false,
                shift: false,
                alt: false,
                super_key: false,
            }),
            when: None,
            repeatable: false,
        });
        settings.bindings.push(BindingConfig {
            command: "close_pane".into(),
            binding: BindingDef::Leader(KeyComboDef {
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

    fn tab_settings_with_leader(key: &str) -> Settings {
        let mut settings = Self::settings_with_leader(key);
        for (command, second) in [
            ("open_in_new_tab", "c"),
            ("next_tab", "n"),
            ("prev_tab", "p"),
        ] {
            settings.bindings.push(BindingConfig {
                command: command.into(),
                binding: BindingDef::Leader(KeyComboDef {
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
    let first = app.world_mut().spawn((Window::default(), Active)).id();
    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::clear_input_frame(&mut app);
    app.world_mut().entity_mut(first).remove::<Active>();
    app.world_mut().spawn((Window::default(), Active));
    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();
    assert!(ShortcutFixture::invocations(&mut app).is_empty());
}

#[test]
fn suppressed_focused_window_blocks_shortcut_dispatch() {
    let mut app = ShortcutFixture::app(None);
    app.world_mut().spawn((
        Window {
            focused: true,
            ..Default::default()
        },
        BypassKeymap,
    ));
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
fn command_caller_entity_is_propagated_to_emitted_invocations() {
    let mut app = ShortcutFixture::app(None);
    let caller = app.world_mut().spawn(CommandCaller).id();

    ShortcutFixture::press(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut app, KeyCode::KeyB);
    app.update();
    ShortcutFixture::release(&mut app, KeyCode::KeyB);
    ShortcutFixture::release(&mut app, KeyCode::ControlLeft);
    ShortcutFixture::clear_input_frame(&mut app);
    ShortcutFixture::press(&mut app, KeyCode::KeyH);
    app.update();

    let emitted = app
        .world_mut()
        .resource_mut::<Messages<CommandInvocation>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].caller, caller);
    assert_eq!(emitted[0].id, "select_pane_left");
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
fn leader_directions_emit_select_pane_commands() {
    for (key, expected) in [
        (KeyCode::KeyH, "select_pane_left"),
        (KeyCode::KeyL, "select_pane_right"),
        (KeyCode::KeyJ, "select_pane_down"),
        (KeyCode::KeyK, "select_pane_up"),
        (KeyCode::KeyS, "space_open"),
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
fn configured_split_and_tab_bindings_emit_commands() {
    let mut split_app =
        ShortcutFixture::app(Some(ShortcutFixture::split_settings_with_leader("b")));
    ShortcutFixture::press(&mut split_app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut split_app, KeyCode::KeyB);
    split_app.update();
    ShortcutFixture::clear_input_frame(&mut split_app);
    ShortcutFixture::release(&mut split_app, KeyCode::KeyB);
    ShortcutFixture::release(&mut split_app, KeyCode::ControlLeft);
    split_app.update();
    ShortcutFixture::clear_input_frame(&mut split_app);
    ShortcutFixture::press(&mut split_app, KeyCode::ShiftLeft);
    ShortcutFixture::press(&mut split_app, KeyCode::Digit5);
    split_app.update();
    assert_eq!(ShortcutFixture::invocations(&mut split_app), ["split_v"]);

    let mut close_app =
        ShortcutFixture::app(Some(ShortcutFixture::current_settings_with_leader("b")));
    ShortcutFixture::press(&mut close_app, KeyCode::ControlLeft);
    ShortcutFixture::press(&mut close_app, KeyCode::KeyB);
    close_app.update();
    ShortcutFixture::clear_input_frame(&mut close_app);
    ShortcutFixture::release(&mut close_app, KeyCode::KeyB);
    ShortcutFixture::release(&mut close_app, KeyCode::ControlLeft);
    close_app.update();
    ShortcutFixture::clear_input_frame(&mut close_app);
    ShortcutFixture::press(&mut close_app, KeyCode::KeyX);
    close_app.update();
    assert_eq!(ShortcutFixture::invocations(&mut close_app), ["close_pane"]);

    for (key, expected) in [
        (KeyCode::KeyN, "next_tab"),
        (KeyCode::KeyP, "prev_tab"),
        (KeyCode::KeyC, "open_in_new_tab"),
    ] {
        let mut tab_app =
            ShortcutFixture::app(Some(ShortcutFixture::tab_settings_with_leader("b")));
        ShortcutFixture::press(&mut tab_app, KeyCode::ControlLeft);
        ShortcutFixture::press(&mut tab_app, KeyCode::KeyB);
        tab_app.update();
        ShortcutFixture::clear_input_frame(&mut tab_app);
        ShortcutFixture::release(&mut tab_app, KeyCode::KeyB);
        ShortcutFixture::release(&mut tab_app, KeyCode::ControlLeft);
        tab_app.update();
        ShortcutFixture::clear_input_frame(&mut tab_app);
        ShortcutFixture::press(&mut tab_app, key);
        tab_app.update();
        assert_eq!(ShortcutFixture::invocations(&mut tab_app), [expected]);
    }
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
    let window = app.world_mut().spawn((Window::default(), Active)).id();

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
    settings.bindings.push(BindingConfig {
        command: "close_pane".into(),
        binding: BindingDef::Unbind,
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
