use bevy_app::prelude::*;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use vmux_desktop::{DesktopSdkHostPlugin, INSPECT_OVERLAY_HOTKEY_ID};
use vmux_flag::FlagPlugin;
use vmux_inspect::OverlayState;
use vmux_manifest::command::{
    Binding, CommandDefinition, KeyCombo, Keymap, Shortcut, Source, When,
};
use vmux_window::hotkey::{
    HotkeyBackend, HotkeyBindingSpec, HotkeyChord, HotkeyId, HotkeyRegistration, HotkeyTriggered,
    InjectHotkeyPress, SyncHotkeysRequest,
};

fn build_hotkey_sync_app(keymap: Keymap) -> App {
    let mut app = App::new();
    app.insert_resource(HotkeyBackend::Headless).add_plugins((
        vmux_test::TestCorePlugins,
        vmux_job::JobsPlugin,
        FlagPlugin,
        DesktopSdkHostPlugin,
    ));
    app.world_mut().spawn(keymap);
    app
}

fn registered_hotkeys(app: &mut App) -> Vec<(String, String)> {
    let mut rows = app
        .world_mut()
        .query::<&HotkeyRegistration>()
        .iter(app.world())
        .map(|registration| (registration.id.0.clone(), registration.chord.to_string()))
        .collect::<Vec<_>>();
    rows.sort();
    rows
}

#[test]
fn global_keymap_changes_emit_sync_hotkeys_and_update_registrations_live() {
    let definitions = vec![
        CommandDefinition {
            id: INSPECT_OVERLAY_HOTKEY_ID.into(),
            label: "Toggle Inspect Overlay".into(),
            group: "Global".into(),
            shortcuts: vec![vmux_manifest::command::CommandShortcut {
                chord: false,
                key: "Ctrl+Shift+I".into(),
                when: Some("global".into()),
                repeatable: false,
            }],
            ..Default::default()
        },
        CommandDefinition {
            id: "editor_save".into(),
            label: "Save File".into(),
            group: "Editor".into(),
            shortcuts: vec![vmux_manifest::command::CommandShortcut {
                chord: false,
                key: "Super+s".into(),
                when: Some("files.editor.vscode".into()),
                repeatable: false,
            }],
            ..Default::default()
        },
    ];
    let mut app = build_hotkey_sync_app(Keymap::from(&definitions));

    app.update();

    let initial_chord = HotkeyChord::try_from("Ctrl+Shift+I").expect("valid initial chord");
    let initial_requests: Vec<SyncHotkeysRequest> = app
        .world()
        .resource::<Messages<SyncHotkeysRequest>>()
        .iter_current_update_messages()
        .cloned()
        .collect();
    assert_eq!(
        initial_requests,
        vec![SyncHotkeysRequest {
            bindings: vec![HotkeyBindingSpec {
                id: HotkeyId::from(INSPECT_OVERLAY_HOTKEY_ID),
                chord: initial_chord,
            }],
        }]
    );
    assert_eq!(
        registered_hotkeys(&mut app),
        vec![(
            INSPECT_OVERLAY_HOTKEY_ID.to_string(),
            "Ctrl+Shift+I".to_string()
        )]
    );

    let keymap_entity = app
        .world_mut()
        .query_filtered::<Entity, With<Keymap>>()
        .single(app.world())
        .expect("keymap entity");
    {
        let mut keymap = app
            .world_mut()
            .get_mut::<Keymap>(keymap_entity)
            .expect("keymap component");
        keymap.extend([(
            Source::User,
            Binding {
                shortcut: Shortcut::Direct(("Ctrl+Alt+s").parse::<KeyCombo>().ok().unwrap()),
                command: "editor_save".to_string(),
                when: When::try_from("files.editor.vscode").ok(),
                repeatable: false,
            },
        )]);
    }
    app.update();
    assert_eq!(
        app.world()
            .resource::<Messages<SyncHotkeysRequest>>()
            .iter_current_update_messages()
            .count(),
        0,
        "non-global shortcut changes must not emit redundant SyncHotkeysRequest"
    );

    let rebound_chord = HotkeyChord::try_from("Alt+Space").expect("valid rebound chord");
    {
        let mut keymap = app
            .world_mut()
            .get_mut::<Keymap>(keymap_entity)
            .expect("keymap component");
        keymap
            .bindings
            .retain(|(_, binding)| binding.command != INSPECT_OVERLAY_HOTKEY_ID);
        keymap.extend([(
            Source::User,
            Binding {
                shortcut: Shortcut::Direct(("Alt+Space").parse::<KeyCombo>().ok().unwrap()),
                command: INSPECT_OVERLAY_HOTKEY_ID.to_string(),
                when: When::try_from("global").ok(),
                repeatable: false,
            },
        )]);
    }
    app.update();

    let rebound_requests: Vec<SyncHotkeysRequest> = app
        .world()
        .resource::<Messages<SyncHotkeysRequest>>()
        .iter_current_update_messages()
        .cloned()
        .collect();
    assert_eq!(
        rebound_requests,
        vec![SyncHotkeysRequest {
            bindings: vec![HotkeyBindingSpec {
                id: HotkeyId::from(INSPECT_OVERLAY_HOTKEY_ID),
                chord: rebound_chord,
            }],
        }]
    );
    assert_eq!(
        registered_hotkeys(&mut app),
        vec![(
            INSPECT_OVERLAY_HOTKEY_ID.to_string(),
            "Alt+Space".to_string()
        )]
    );

    assert!(
        !app.world_mut()
            .query::<&OverlayState>()
            .single(app.world())
            .unwrap()
            .open
    );
    app.world_mut().write_message(InjectHotkeyPress {
        chord: initial_chord,
    });
    app.update();
    assert!(
        !app.world_mut()
            .query::<&OverlayState>()
            .single(app.world())
            .unwrap()
            .open,
        "old chord must no longer trigger after live rebind"
    );

    app.world_mut().write_message(InjectHotkeyPress {
        chord: rebound_chord,
    });
    app.update();
    assert!(
        app.world()
            .resource::<Messages<HotkeyTriggered>>()
            .iter_current_update_messages()
            .any(|event| event.id.0 == INSPECT_OVERLAY_HOTKEY_ID && event.chord == rebound_chord)
    );
    assert!(
        app.world_mut()
            .query::<&OverlayState>()
            .single(app.world())
            .unwrap()
            .open
    );

    {
        let mut keymap = app
            .world_mut()
            .get_mut::<Keymap>(keymap_entity)
            .expect("keymap component");
        keymap
            .bindings
            .retain(|(_, binding)| binding.command != INSPECT_OVERLAY_HOTKEY_ID);
    }
    app.update();
    assert_eq!(
        app.world()
            .resource::<Messages<SyncHotkeysRequest>>()
            .iter_current_update_messages()
            .cloned()
            .collect::<Vec<_>>(),
        vec![SyncHotkeysRequest {
            bindings: Vec::new()
        }]
    );
    assert!(registered_hotkeys(&mut app).is_empty());
}
