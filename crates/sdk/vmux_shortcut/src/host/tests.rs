use bevy_app::TaskPoolPlugin;
use bevy_ecs::message::Messages;
use bevy_input::keyboard::KeyCode;
use vmux_api::input::KeyModifiers;
use vmux_ecs::input::NativeKeyCapture;
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{UiIpcPlugin, UnixMillis};
use vmux_i18n::Locale;
use vmux_manifest::RegistryPlugin;
use vmux_manifest::command::{
    Binding, CommandDefinition, CommandInvocation, CommandShortcut, KeyCombo, Keymap, Modifiers,
    ResolvedLocale, Shortcut, Source, When,
};

use super::*;
use crate::{ProbePress, ProbeStatus, Stroke};

struct CatalogFixture;

impl CatalogFixture {
    fn def(id: &str, label: &str, group: &str) -> CommandDefinition {
        CommandDefinition {
            id: id.into(),
            label: label.into(),
            group: group.into(),
            ..Default::default()
        }
    }

    fn definitions(panes: bool, tabs: bool) -> Vec<CommandDefinition> {
        let mut defs = Vec::new();
        if panes {
            let mut close = Self::def("close_pane", "Close Pane", "Layout > Pane");
            close.shortcuts.push(CommandShortcut {
                chord: true,
                key: "Ctrl+b, x".to_string(),
                when: None,
                repeatable: false,
            });
            let mut rotate = Self::def("rotate_forward", "Rotate Panes Forward", "Layout > Pane");
            rotate.hidden = true;
            rotate.shortcuts.push(CommandShortcut {
                chord: true,
                key: "Ctrl+b, r".to_string(),
                when: None,
                repeatable: false,
            });
            defs.push(close);
            defs.push(rotate);
        }
        if tabs {
            let mut open = Self::def("open_in_new_tab", "Open in New Tab", "Layout > Tab");
            open.shortcuts.push(CommandShortcut {
                chord: false,
                key: "Super+t".to_string(),
                when: None,
                repeatable: false,
            });
            defs.push(open);
        }
        defs
    }

    fn stroke(code: &str, ctrl: bool) -> Stroke {
        Stroke {
            code: code.to_string(),
            label: code.to_string(),
            ctrl,
            ..Default::default()
        }
    }

    fn probe_app(keymap: Keymap, definitions: Vec<CommandDefinition>) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            TimePlugin,
            UiIpcPlugin,
            RegistryPlugin,
        ))
        .add_message::<CommandInvocation>()
        .add_plugins(ShortcutPlugin::default());
        app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));
        app.world_mut().spawn(Keymap::default());
        for definition in definitions {
            app.world_mut().spawn(definition);
        }
        let view = app.world_mut().spawn(CatalogView).id();
        app.update();
        let mut keymaps = app.world_mut().query::<&mut Keymap>();
        *keymaps.single_mut(app.world_mut()).unwrap() = keymap;
        app.update();
        (app, view)
    }

    fn chord_app() -> (App, Entity) {
        let mut keymap = Keymap::default();
        keymap.registered.insert("stack_close".into());
        keymap.chord_timeout_ms = 1_000;
        let prefix = KeyCombo {
            key: KeyCode::KeyG,
            modifiers: Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        };
        let second = KeyCombo {
            key: KeyCode::KeyX,
            modifiers: Modifiers::default(),
        };
        keymap.extend([(
            Source::Settings,
            Binding {
                shortcut: Shortcut::Chord(prefix, second),
                command: "stack_close".into(),
                when: None,
                repeatable: false,
            },
        )]);
        let definitions = vec![Self::def("stack_close", "Close Stack", "Stack")];
        Self::probe_app(keymap, definitions)
    }

    fn snapshot(app: &App, view: Entity) -> CatalogSnapshot {
        app.world()
            .get::<CatalogSnapshot>(view)
            .cloned()
            .expect("CatalogSnapshot on view")
    }
}

#[test]
fn probe_waits_for_and_resolves_a_chord() {
    let (mut app, view) = CatalogFixture::chord_app();
    let now = UnixMillis::now().0;

    app.world_mut().write_message(ProbePressRequest {
        target: view,
        stroke: CatalogFixture::stroke("KeyG", true),
        pressed_at_ms: Some(now),
    });
    app.update();
    assert_eq!(
        *app.world().get::<ProbeMatch>(view).unwrap(),
        ProbeMatch::Pending
    );
    assert_eq!(
        CatalogFixture::snapshot(&app, view).probe_status,
        ProbeStatus::Pending
    );

    app.world_mut().write_message(ProbePressRequest {
        target: view,
        stroke: CatalogFixture::stroke("KeyX", true),
        pressed_at_ms: Some(now + 500),
    });
    app.update();
    assert_eq!(
        *app.world().get::<ProbeMatch>(view).unwrap(),
        ProbeMatch::Direct
    );
    assert_eq!(
        CatalogFixture::snapshot(&app, view).probe_status,
        ProbeStatus::Match(vec!["Stack > Close Stack".to_string()])
    );

    app.world_mut()
        .write_message(ProbeClearRequest { target: view });
    app.update();
    assert_eq!(
        CatalogFixture::snapshot(&app, view).probe_status,
        ProbeStatus::Idle
    );
}

#[test]
fn probe_restarts_from_a_failed_chord_second_key() {
    let mut keymap = Keymap::default();
    keymap
        .registered
        .extend(["stack_close".to_string(), "new".to_string()]);
    keymap.chord_timeout_ms = 1_000;
    keymap.extend([
        (
            Source::Settings,
            Binding {
                shortcut: Shortcut::Chord(
                    KeyCombo {
                        key: KeyCode::KeyG,
                        modifiers: Modifiers {
                            ctrl: true,
                            ..Modifiers::default()
                        },
                    },
                    KeyCombo {
                        key: KeyCode::KeyX,
                        modifiers: Modifiers::default(),
                    },
                ),
                command: "stack_close".into(),
                when: None,
                repeatable: false,
            },
        ),
        (
            Source::Settings,
            Binding {
                shortcut: Shortcut::Direct(KeyCombo {
                    key: KeyCode::KeyN,
                    modifiers: Modifiers::default(),
                }),
                command: "new".into(),
                when: None,
                repeatable: false,
            },
        ),
    ]);
    let definitions = vec![
        CatalogFixture::def("stack_close", "Close Stack", "Stack"),
        CatalogFixture::def("new", "New", "Stack"),
    ];
    let (mut app, view) = CatalogFixture::probe_app(keymap, definitions);
    let now = UnixMillis::now().0;

    app.world_mut().trigger(ProbePress::from((
        view,
        CatalogFixture::stroke("KeyG", true),
        now,
    )));
    app.world_mut().trigger(ProbePress::from((
        view,
        CatalogFixture::stroke("KeyN", false),
        now + 500,
    )));
    app.update();

    assert_eq!(
        app.world().get::<ProbeSequence>(view).unwrap().0,
        vec![Stroke {
            code: "KeyN".to_string(),
            label: "N".to_string(),
            ..Default::default()
        }]
    );
    assert_eq!(
        *app.world().get::<ProbeMatch>(view).unwrap(),
        ProbeMatch::Direct
    );
}

#[test]
fn chord_prefix_wins_over_a_direct_binding() {
    let mut keymap = Keymap::default();
    keymap
        .registered
        .extend(["stack_close".to_string(), "leader".to_string()]);
    keymap.chord_timeout_ms = 1_000;
    let ctrl_b = KeyCombo {
        key: KeyCode::KeyB,
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    };
    keymap.extend([
        (
            Source::Settings,
            Binding {
                shortcut: Shortcut::Chord(
                    ctrl_b,
                    KeyCombo {
                        key: KeyCode::KeyX,
                        modifiers: Modifiers::default(),
                    },
                ),
                command: "stack_close".into(),
                when: None,
                repeatable: false,
            },
        ),
        (
            Source::Settings,
            Binding {
                shortcut: Shortcut::Direct(ctrl_b),
                command: "leader".into(),
                when: None,
                repeatable: false,
            },
        ),
    ]);
    let definitions = vec![
        CatalogFixture::def("stack_close", "Close Stack", "Stack"),
        CatalogFixture::def("leader", "Leader", "Stack"),
    ];
    let (mut app, view) = CatalogFixture::probe_app(keymap, definitions);
    let now = UnixMillis::now().0;

    app.world_mut().trigger(ProbePress::from((
        view,
        CatalogFixture::stroke("KeyB", true),
        now,
    )));
    app.update();
    assert_eq!(
        *app.world().get::<ProbeMatch>(view).unwrap(),
        ProbeMatch::Pending
    );

    app.world_mut().trigger(ProbePress::from((
        view,
        CatalogFixture::stroke("KeyX", false),
        now + 500,
    )));
    app.update();
    assert_eq!(
        *app.world().get::<ProbeMatch>(view).unwrap(),
        ProbeMatch::Direct
    );
    assert_eq!(
        CatalogFixture::snapshot(&app, view).probe_status,
        ProbeStatus::Match(vec!["Stack > Close Stack".to_string()])
    );
}

#[test]
fn capture_escape_clears_the_current_shortcut() {
    let (mut app, view) = CatalogFixture::chord_app();
    let now = UnixMillis::now().0;

    app.world_mut().trigger(ProbePress::from((
        view,
        CatalogFixture::stroke("KeyG", true),
        now,
    )));
    app.world_mut().trigger(ProbePress::from((
        view,
        CatalogFixture::stroke("Escape", false),
        now + 100,
    )));
    app.update();

    assert!(app.world().get::<ProbeSequence>(view).unwrap().0.is_empty());
    assert_eq!(
        *app.world().get::<ProbeMatch>(view).unwrap(),
        ProbeMatch::Idle
    );
}

#[test]
fn pending_probe_expires_in_host_state() {
    let (mut app, view) = CatalogFixture::chord_app();
    let now = UnixMillis::now().0;

    app.world_mut().trigger(ProbePress::from((
        view,
        CatalogFixture::stroke("KeyG", true),
        now,
    )));
    app.update();
    assert_eq!(
        *app.world().get::<ProbeMatch>(view).unwrap(),
        ProbeMatch::Pending
    );

    app.world_mut().get_mut::<ProbePendingAt>(view).unwrap().0 = Some(now - 2_000);
    app.update();

    assert!(app.world().get::<ProbeSequence>(view).unwrap().0.is_empty());
    assert_eq!(
        *app.world().get::<ProbeMatch>(view).unwrap(),
        ProbeMatch::Idle
    );
    assert_eq!(
        CatalogFixture::snapshot(&app, view).probe_status,
        ProbeStatus::Idle
    );
}

#[test]
fn projected_groups_include_only_matching_shortcuts() {
    let (mut app, view) = CatalogFixture::chord_app();
    let now = UnixMillis::now().0;

    app.world_mut().trigger(ProbePress::from((
        view,
        CatalogFixture::stroke("KeyG", true),
        now,
    )));
    app.update();
    let state = CatalogFixture::snapshot(&app, view);

    assert_eq!(state.groups.len(), 1);
    assert_eq!(state.groups[0].entries.len(), 1);
    assert!(state.groups[0].entries[0].shortcuts[0].emphasized);
    assert_eq!(state.probe_status, ProbeStatus::Pending);
}

#[test]
fn canonical_keymap_updates_reproject_without_retained_catalog() {
    let definitions = CatalogFixture::definitions(true, false);
    let keymap = Keymap::from(&definitions);
    let (mut app, view) = CatalogFixture::probe_app(keymap, definitions);
    let initial_count = CatalogFixture::snapshot(&app, view).shortcut_count;

    for definition in CatalogFixture::definitions(false, true) {
        app.world_mut().spawn(definition);
    }
    app.update();

    let state = CatalogFixture::snapshot(&app, view);
    assert!(state.shortcut_count > initial_count);
    assert!(
        state
            .groups
            .iter()
            .flat_map(|group| &group.entries)
            .any(|entry| entry.id == "open_in_new_tab")
    );
}

#[test]
fn projection_lists_hidden_and_visible_shortcuts_and_chords() {
    let definitions = CatalogFixture::definitions(true, true);
    let keymap = Keymap::from(&definitions);
    let (app, view) = CatalogFixture::probe_app(keymap, definitions);
    let state = CatalogFixture::snapshot(&app, view);
    let names = state
        .groups
        .iter()
        .flat_map(|group| group.entries.iter())
        .map(|entry| entry.name.as_str())
        .collect::<Vec<_>>();

    assert!(
        names
            .iter()
            .any(|name| name.contains("Rotate Panes Forward"))
    );
    assert!(names.iter().any(|name| name.contains("Open in New Tab")));

    let shortcut = state
        .groups
        .iter()
        .flat_map(|group| &group.entries)
        .filter(|entry| entry.id == "close_pane")
        .flat_map(|entry| &entry.shortcuts)
        .find(|shortcut| shortcut.strokes.len() == 2)
        .expect("close pane chord");

    assert_eq!(shortcut.strokes[0].code, "KeyB");
    assert!(shortcut.strokes[0].ctrl);
    assert_eq!(shortcut.strokes[1].code, "KeyX");
    assert_eq!(shortcut.strokes[1].label, "X");
    assert!(!shortcut.strokes[1].ctrl);
}

#[test]
fn projection_marks_the_binding_selected_by_runtime_context() {
    let mut keymap = Keymap::default();
    let combo = KeyCombo {
        key: KeyCode::Escape,
        modifiers: Modifiers::default(),
    };
    keymap.extend([
        (
            Source::Settings,
            Binding {
                shortcut: Shortcut::Direct(combo),
                command: "close_pane".into(),
                when: When::try_from("!chat.selector").ok(),
                repeatable: false,
            },
        ),
        (
            Source::Settings,
            Binding {
                shortcut: Shortcut::Direct(combo),
                command: "stack_close".into(),
                when: None,
                repeatable: false,
            },
        ),
    ]);
    let definitions = vec![
        CatalogFixture::def("close_pane", "Close Pane", "Layout > Pane"),
        CatalogFixture::def("stack_close", "Close Stack", "Layout > Stack"),
    ];
    keymap
        .registered
        .extend(definitions.iter().map(|definition| definition.id.clone()));

    let (app, view) = CatalogFixture::probe_app(keymap, definitions);
    let state = CatalogFixture::snapshot(&app, view);
    let resolving = state
        .groups
        .iter()
        .flat_map(|group| &group.entries)
        .filter(|entry| entry.shortcuts.iter().any(|shortcut| shortcut.resolves))
        .map(|entry| entry.id.as_str())
        .collect::<Vec<_>>();

    assert_eq!(resolving, ["close_pane"]);
}

#[test]
fn focused_catalog_view_owns_capture_handles_double_close_and_tab_release() {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        TimePlugin,
        UiIpcPlugin,
        RegistryPlugin,
    ))
    .add_plugins(ShortcutPlugin::default());
    let view = app
        .world_mut()
        .spawn((
            CatalogView,
            CaptureFocus {
                focused: true,
                released: false,
            },
        ))
        .id();

    app.update();
    assert!(app.world().entity(view).contains::<NativeKeyCapture>());

    app.world_mut()
        .resource_mut::<Messages<NativeKeyInput>>()
        .write(NativeKeyInput {
            key: Some(KeyCode::KeyH),
            native_code: 0x04,
            text: "h".to_string(),
            modifiers: KeyModifiers::default(),
            repeat: false,
            captured: true,
            claim: None,
            pressed_at_ms: 1,
        });
    app.update();
    assert_eq!(
        app.world().get::<ProbeSequence>(view).unwrap().0,
        vec![Stroke {
            code: "KeyH".to_string(),
            label: "H".to_string(),
            ..Default::default()
        }]
    );

    for pressed_at_ms in [2, 3] {
        app.world_mut()
            .resource_mut::<Messages<NativeKeyInput>>()
            .write(NativeKeyInput {
                key: Some(KeyCode::KeyW),
                native_code: 0x0D,
                text: "w".to_string(),
                modifiers: KeyModifiers {
                    super_key: true,
                    ..Default::default()
                },
                repeat: false,
                captured: true,
                claim: None,
                pressed_at_ms,
            });
    }
    app.update();
    let closes = app
        .world_mut()
        .resource_mut::<Messages<CloseViewRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(closes, vec![CloseViewRequest { target: view }]);

    app.world_mut()
        .resource_mut::<Messages<NativeKeyInput>>()
        .write(NativeKeyInput {
            key: Some(KeyCode::Tab),
            native_code: 0x30,
            text: "\t".to_string(),
            modifiers: KeyModifiers::default(),
            repeat: false,
            captured: true,
            claim: None,
            pressed_at_ms: 4,
        });
    app.update();
    assert!(!app.world().entity(view).contains::<NativeKeyCapture>());

    app.world_mut()
        .get_mut::<CaptureFocus>(view)
        .unwrap()
        .focused = false;
    app.update();
    assert!(!app.world().entity(view).contains::<NativeKeyCapture>());

    app.world_mut()
        .get_mut::<CaptureFocus>(view)
        .unwrap()
        .focused = true;
    app.update();
    assert!(app.world().entity(view).contains::<NativeKeyCapture>());
}
