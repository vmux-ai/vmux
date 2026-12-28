#![cfg(feature = "hotkey")]

use bevy_app::{App, PostUpdate};
use bevy_ecs::prelude::*;
use vmux_ecs::Active;
use vmux_window::hotkey::{
    HotkeyBackend, HotkeyBindingSpec, HotkeyChord, HotkeyHandleGuard, HotkeyId, HotkeyKey,
    HotkeyModifiers, HotkeyPlugin, HotkeyRegistration, HotkeyRegistrationFailed, HotkeyTriggered,
    InjectHotkeyPress, RebindHotkeyRequest, RegisterHotkeyRequest, SyncHotkeysRequest,
    UnregisterHotkeyRequest,
};

#[derive(Resource, Default)]
struct RecordedTriggers(Vec<HotkeyTriggered>);

#[derive(Resource, Default)]
struct RecordedObserverTriggers(Vec<HotkeyTriggered>);

#[derive(Resource, Default)]
struct RecordedFailures(Vec<HotkeyRegistrationFailed>);

fn headless_app() -> App {
    let mut app = App::new();
    app.insert_resource(HotkeyBackend::Headless)
        .init_resource::<RecordedTriggers>()
        .init_resource::<RecordedObserverTriggers>()
        .init_resource::<RecordedFailures>()
        .add_plugins(HotkeyPlugin)
        .add_systems(PostUpdate, (collect_triggers, collect_failures))
        .add_observer(observe_trigger);
    app
}

fn collect_triggers(
    mut reader: MessageReader<HotkeyTriggered>,
    mut recorded: ResMut<RecordedTriggers>,
) {
    for event in reader.read() {
        recorded.0.push(event.clone());
    }
}

fn collect_failures(
    mut reader: MessageReader<HotkeyRegistrationFailed>,
    mut recorded: ResMut<RecordedFailures>,
) {
    for event in reader.read() {
        recorded.0.push(event.clone());
    }
}

fn observe_trigger(trigger: On<HotkeyTriggered>, mut recorded: ResMut<RecordedObserverTriggers>) {
    recorded.0.push(trigger.event().clone());
}

#[test]
fn parses_and_roundtrips_chords_with_platform_normalization() {
    let parsed = HotkeyChord::try_from("CmdOrCtrl+Shift+K").expect("parse CmdOrCtrl+Shift+K");
    assert_eq!(parsed.key, HotkeyKey::K);
    assert!(parsed.modifiers.shift);
    assert!(!parsed.modifiers.alt);
    if cfg!(target_os = "macos") {
        assert!(parsed.modifiers.super_key);
        assert!(!parsed.modifiers.control);
        assert_eq!(parsed.to_string(), "Shift+Super+K");
    } else {
        assert!(parsed.modifiers.control);
        assert!(!parsed.modifiers.super_key);
        assert_eq!(parsed.to_string(), "Ctrl+Shift+K");
    }

    let reparsed = HotkeyChord::try_from(parsed.to_string().as_str()).expect("roundtrip chord");
    assert_eq!(reparsed, parsed);

    let alt_space = HotkeyChord::try_from("Alt+Space").expect("parse Alt+Space");
    assert_eq!(
        alt_space,
        HotkeyChord {
            modifiers: HotkeyModifiers {
                alt: true,
                ..HotkeyModifiers::default()
            },
            key: HotkeyKey::Space,
        }
    );
    assert_eq!(alt_space.to_string(), "Alt+Space");

    let ctrl_alt_f1 = HotkeyChord::try_from("Ctrl+Alt+F1").expect("parse Ctrl+Alt+F1");
    assert_eq!(
        ctrl_alt_f1,
        HotkeyChord {
            modifiers: HotkeyModifiers {
                control: true,
                alt: true,
                ..HotkeyModifiers::default()
            },
            key: HotkeyKey::F1,
        }
    );
    assert_eq!(ctrl_alt_f1.to_string(), "Ctrl+Alt+F1");
}

#[test]
fn rejects_invalid_chord_strings() {
    for invalid in [
        "",
        "   ",
        "Ctrl+Shift",
        "Ctrl++K",
        "+K",
        "Ctrl+",
        "Ctrl+A+B",
        "Ctrl+Ctrl+K",
        "Super+Cmd+K",
        "Ctrl+NotAKey",
    ] {
        assert!(
            HotkeyChord::try_from(invalid).is_err(),
            "expected `{invalid}` to fail parsing"
        );
    }
}

#[test]
fn registers_and_dispatches_injected_hotkey_presses() {
    let mut app = headless_app();
    let chord = HotkeyChord::try_from("CmdOrCtrl+Shift+K").expect("parse chord");

    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("command_palette"),
        chord,
    });
    app.update();

    assert!(app.world().resource::<RecordedFailures>().0.is_empty());

    let registrations: Vec<(&HotkeyRegistration, &Active, &HotkeyHandleGuard)> = app
        .world_mut()
        .query::<(&HotkeyRegistration, &Active, &HotkeyHandleGuard)>()
        .iter(app.world())
        .collect();
    assert_eq!(registrations.len(), 1);
    assert_eq!(registrations[0].0.id, HotkeyId::from("command_palette"));
    assert_eq!(registrations[0].0.chord, chord);
    assert!(registrations[0].0.active);

    app.world_mut().write_message(InjectHotkeyPress { chord });
    app.update();

    let expected = HotkeyTriggered {
        id: HotkeyId::from("command_palette"),
        chord,
    };
    assert_eq!(
        app.world().resource::<RecordedTriggers>().0,
        vec![expected.clone()]
    );
    assert_eq!(
        app.world().resource::<RecordedObserverTriggers>().0,
        vec![expected]
    );
}

#[test]
fn rejects_duplicate_chord_and_duplicate_id_conflicts() {
    let mut app = headless_app();
    let chord_a = HotkeyChord::try_from("Alt+Space").expect("parse Alt+Space");
    let chord_b = HotkeyChord::try_from("Ctrl+Alt+F1").expect("parse Ctrl+Alt+F1");

    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("launcher"),
        chord: chord_a,
    });
    app.update();

    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("other_launcher"),
        chord: chord_a,
    });
    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("launcher"),
        chord: chord_b,
    });
    app.update();

    let failures = &app.world().resource::<RecordedFailures>().0;
    assert_eq!(failures.len(), 2);
    assert_eq!(failures[0].id, HotkeyId::from("other_launcher"));
    assert_eq!(failures[0].chord, chord_a);
    assert_eq!(failures[1].id, HotkeyId::from("launcher"));
    assert_eq!(failures[1].chord, chord_b);

    let count = app
        .world_mut()
        .query::<&HotkeyRegistration>()
        .iter(app.world())
        .count();
    assert_eq!(count, 1);
}

#[test]
fn unregisters_and_allows_reregistration_lifecycle() {
    let mut app = headless_app();
    let chord = HotkeyChord::try_from("Ctrl+Alt+F1").expect("parse Ctrl+Alt+F1");

    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("quick_capture"),
        chord,
    });
    app.update();

    app.world_mut().write_message(UnregisterHotkeyRequest {
        id: HotkeyId::from("quick_capture"),
    });
    app.update();

    let remaining = app
        .world_mut()
        .query::<&HotkeyRegistration>()
        .iter(app.world())
        .count();
    assert_eq!(remaining, 0);

    app.world_mut().write_message(InjectHotkeyPress { chord });
    app.update();
    assert!(app.world().resource::<RecordedTriggers>().0.is_empty());

    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("quick_capture_v2"),
        chord,
    });
    app.update();

    assert!(app.world().resource::<RecordedFailures>().0.is_empty());

    app.world_mut().write_message(InjectHotkeyPress { chord });
    app.update();

    assert_eq!(
        app.world().resource::<RecordedTriggers>().0,
        vec![HotkeyTriggered {
            id: HotkeyId::from("quick_capture_v2"),
            chord,
        }]
    );
}

#[test]
fn rejects_empty_hotkey_id_and_handles_same_frame_replacement() {
    let mut app = headless_app();
    let chord = HotkeyChord::try_from("Alt+Space").expect("parse Alt+Space");

    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("   "),
        chord,
    });
    app.update();
    assert_eq!(app.world().resource::<RecordedFailures>().0.len(), 1);

    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("primary"),
        chord,
    });
    app.update();

    app.world_mut().write_message(UnregisterHotkeyRequest {
        id: HotkeyId::from("primary"),
    });
    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("replacement"),
        chord,
    });
    app.update();

    assert_eq!(app.world().resource::<RecordedFailures>().0.len(), 1);
    let ids: Vec<HotkeyId> = app
        .world_mut()
        .query::<&HotkeyRegistration>()
        .iter(app.world())
        .map(|registration| registration.id.clone())
        .collect();
    assert_eq!(ids, vec![HotkeyId::from("replacement")]);
}

#[test]
fn roundtrips_all_standard_hotkey_keys() {
    let all_keys = [
        HotkeyKey::A,
        HotkeyKey::B,
        HotkeyKey::C,
        HotkeyKey::D,
        HotkeyKey::E,
        HotkeyKey::F,
        HotkeyKey::G,
        HotkeyKey::H,
        HotkeyKey::I,
        HotkeyKey::J,
        HotkeyKey::K,
        HotkeyKey::L,
        HotkeyKey::M,
        HotkeyKey::N,
        HotkeyKey::O,
        HotkeyKey::P,
        HotkeyKey::Q,
        HotkeyKey::R,
        HotkeyKey::S,
        HotkeyKey::T,
        HotkeyKey::U,
        HotkeyKey::V,
        HotkeyKey::W,
        HotkeyKey::X,
        HotkeyKey::Y,
        HotkeyKey::Z,
        HotkeyKey::Digit0,
        HotkeyKey::Digit1,
        HotkeyKey::Digit2,
        HotkeyKey::Digit3,
        HotkeyKey::Digit4,
        HotkeyKey::Digit5,
        HotkeyKey::Digit6,
        HotkeyKey::Digit7,
        HotkeyKey::Digit8,
        HotkeyKey::Digit9,
        HotkeyKey::F1,
        HotkeyKey::F2,
        HotkeyKey::F3,
        HotkeyKey::F4,
        HotkeyKey::F5,
        HotkeyKey::F6,
        HotkeyKey::F7,
        HotkeyKey::F8,
        HotkeyKey::F9,
        HotkeyKey::F10,
        HotkeyKey::F11,
        HotkeyKey::F12,
        HotkeyKey::Space,
        HotkeyKey::Enter,
        HotkeyKey::Escape,
        HotkeyKey::Tab,
        HotkeyKey::Backspace,
        HotkeyKey::Delete,
        HotkeyKey::Up,
        HotkeyKey::Down,
        HotkeyKey::Left,
        HotkeyKey::Right,
        HotkeyKey::Comma,
        HotkeyKey::Period,
        HotkeyKey::Slash,
        HotkeyKey::Semicolon,
        HotkeyKey::Minus,
        HotkeyKey::Equal,
        HotkeyKey::BracketLeft,
        HotkeyKey::BracketRight,
        HotkeyKey::Backslash,
        HotkeyKey::Grave,
    ];

    for key in all_keys {
        let rendered = key.to_string();
        let parsed = HotkeyKey::try_from(rendered.as_str()).expect("roundtrip HotkeyKey");
        assert_eq!(parsed, key);
    }
}

#[test]
fn native_backend_handles_registration_or_reports_failure_cleanly() {
    let mut app = App::new();
    app.init_resource::<RecordedFailures>()
        .add_plugins(HotkeyPlugin)
        .add_systems(PostUpdate, collect_failures);

    let chord = HotkeyChord::try_from("Ctrl+Alt+Shift+F12").expect("parse chord");
    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("native_probe"),
        chord,
    });
    app.update();

    let registered = app
        .world_mut()
        .query::<&HotkeyRegistration>()
        .iter(app.world())
        .count();
    let failures = app.world().resource::<RecordedFailures>().0.len();

    if cfg!(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux"
    )) {
        assert_eq!(registered + failures, 1);
        if registered == 1 {
            app.world_mut().write_message(UnregisterHotkeyRequest {
                id: HotkeyId::from("native_probe"),
            });
            app.update();
            assert_eq!(
                app.world_mut()
                    .query::<&HotkeyRegistration>()
                    .iter(app.world())
                    .count(),
                0
            );
        }
    } else {
        assert_eq!(registered, 0);
        assert_eq!(failures, 1);
    }
}

#[test]
fn rebind_updates_active_hotkey_and_preserves_old_on_conflict() {
    let mut app = headless_app();
    let old_chord = HotkeyChord::try_from("Alt+Space").expect("parse Alt+Space");
    let new_chord = HotkeyChord::try_from("Ctrl+Alt+F2").expect("parse Ctrl+Alt+F2");
    let other_chord = HotkeyChord::try_from("Ctrl+Alt+F3").expect("parse Ctrl+Alt+F3");

    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("inspect_overlay"),
        chord: old_chord,
    });
    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from("quick_capture"),
        chord: other_chord,
    });
    app.update();

    app.world_mut().write_message(RebindHotkeyRequest {
        id: HotkeyId::from("inspect_overlay"),
        chord: other_chord,
    });
    app.update();
    assert_eq!(app.world().resource::<RecordedFailures>().0.len(), 1);

    app.world_mut()
        .write_message(InjectHotkeyPress { chord: old_chord });
    app.update();
    assert_eq!(
        app.world().resource::<RecordedTriggers>().0,
        vec![HotkeyTriggered {
            id: HotkeyId::from("inspect_overlay"),
            chord: old_chord,
        }]
    );

    app.world_mut().write_message(RebindHotkeyRequest {
        id: HotkeyId::from("inspect_overlay"),
        chord: new_chord,
    });
    app.update();
    assert_eq!(app.world().resource::<RecordedFailures>().0.len(), 1);

    app.world_mut().resource_mut::<RecordedTriggers>().0.clear();
    app.world_mut()
        .write_message(InjectHotkeyPress { chord: old_chord });
    app.world_mut()
        .write_message(InjectHotkeyPress { chord: new_chord });
    app.update();

    assert_eq!(
        app.world().resource::<RecordedTriggers>().0,
        vec![HotkeyTriggered {
            id: HotkeyId::from("inspect_overlay"),
            chord: new_chord,
        }]
    );
}

#[test]
fn sync_hotkeys_reconciles_adds_updates_swaps_and_removals_without_churn() {
    let mut app = headless_app();
    let chord_a = HotkeyChord::try_from("Ctrl+Alt+F1").expect("parse Ctrl+Alt+F1");
    let chord_b = HotkeyChord::try_from("Ctrl+Alt+F2").expect("parse Ctrl+Alt+F2");
    let chord_c = HotkeyChord::try_from("Ctrl+Alt+F3").expect("parse Ctrl+Alt+F3");

    app.world_mut().write_message(SyncHotkeysRequest {
        bindings: vec![
            HotkeyBindingSpec {
                id: HotkeyId::from("global_a"),
                chord: chord_a,
            },
            HotkeyBindingSpec {
                id: HotkeyId::from("global_b"),
                chord: chord_b,
            },
        ],
    });
    app.update();

    let entity_a_initial = app
        .world_mut()
        .query::<(Entity, &HotkeyRegistration)>()
        .iter(app.world())
        .find(|(_, reg)| reg.id == HotkeyId::from("global_a"))
        .map(|(entity, _)| entity)
        .expect("global_a registered");

    app.world_mut().write_message(SyncHotkeysRequest {
        bindings: vec![
            HotkeyBindingSpec {
                id: HotkeyId::from("global_a"),
                chord: chord_a,
            },
            HotkeyBindingSpec {
                id: HotkeyId::from("global_b"),
                chord: chord_c,
            },
        ],
    });
    app.update();

    let entity_a_after = app
        .world_mut()
        .query::<(Entity, &HotkeyRegistration)>()
        .iter(app.world())
        .find(|(_, reg)| reg.id == HotkeyId::from("global_a"))
        .map(|(entity, _)| entity)
        .expect("global_a still registered");
    assert_eq!(
        entity_a_initial, entity_a_after,
        "unchanged hotkey registration must not be churned"
    );

    app.world_mut().write_message(SyncHotkeysRequest {
        bindings: vec![
            HotkeyBindingSpec {
                id: HotkeyId::from("global_a"),
                chord: chord_c,
            },
            HotkeyBindingSpec {
                id: HotkeyId::from("global_b"),
                chord: chord_a,
            },
        ],
    });
    app.update();
    assert!(app.world().resource::<RecordedFailures>().0.is_empty());

    app.world_mut()
        .write_message(InjectHotkeyPress { chord: chord_c });
    app.world_mut()
        .write_message(InjectHotkeyPress { chord: chord_a });
    app.update();
    assert_eq!(
        app.world().resource::<RecordedTriggers>().0,
        vec![
            HotkeyTriggered {
                id: HotkeyId::from("global_a"),
                chord: chord_c,
            },
            HotkeyTriggered {
                id: HotkeyId::from("global_b"),
                chord: chord_a,
            },
        ]
    );

    app.world_mut().write_message(SyncHotkeysRequest {
        bindings: Vec::new(),
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&HotkeyRegistration>()
            .iter(app.world())
            .count(),
        0
    );
}
