use super::*;
use crate::{ShortcutProbePress, ShortcutProbeStatus, ShortcutStroke};
use bevy_input::keyboard::KeyCode;
use bevy_window::Window;
use vmux_api::input::KeyModifiers;
use vmux_api::{BinEvent, UiEventPermissions, UiState as UiStateContract, UiStateFrame};
use vmux_cef::prelude::Browsers;
use vmux_contract::PageNavigation;
use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle};
use vmux_contract::layout::window::WindowHost;
use vmux_ecs::UnixMillis;
use vmux_ecs::input::NativeKeyCapture;
use vmux_ecs::page::HostedPage;
use vmux_ecs::{PageMetadata, PageOpenId};
use vmux_feature::command::{
    Binding, CommandDefinition, KeyCombo, Keymap, Modifiers, ResolvedLocale, Shortcut, Source, When,
};
use vmux_feature::manifest::FeatureManifest;
use vmux_i18n::Locale;

#[derive(Resource, Default)]
struct PublishedStates(Vec<(Entity, ShortcutUiState)>);

impl PublishedStates {
    fn record(trigger: On<vmux_ecs::UiEmitEvent>, mut published: ResMut<Self>) {
        if trigger.id != ShortcutUiState::id() {
            return;
        }
        let Ok(frame) = rkyv::from_bytes::<
            UiStateFrame<ShortcutUiState, <ShortcutUiState as UiStateContract>::Update>,
            rkyv::rancor::Error,
        >(trigger.event().payload.as_ref()) else {
            return;
        };
        let previous = published
            .0
            .iter()
            .rev()
            .find(|(page, _)| *page == trigger.target)
            .map(|(_, state)| state.clone());
        let state = match frame {
            UiStateFrame::Snapshot(state) => state,
            UiStateFrame::Updates(updates) => ShortcutUiState::from_updates(previous, updates),
        };
        published.0.push((trigger.target, state));
        trigger.receipt.mark_delivered();
    }
}

struct LayoutCommandFixture;

impl LayoutCommandFixture {
    fn definitions(panes: bool, tabs: bool) -> Vec<CommandDefinition> {
        FeatureManifest::parse(include_str!("../../../vmux_layout/src/vmux.ron"))
            .commands
            .iter()
            .cloned()
            .map(CommandDefinition::from)
            .filter(|definition| {
                panes && matches!(definition.id.as_str(), "close_pane" | "rotate_forward")
                    || tabs && definition.id == "open_in_new_tab"
            })
            .collect()
    }

    fn stroke(code: &str, ctrl: bool) -> ShortcutStroke {
        ShortcutStroke {
            code: code.to_string(),
            label: code.to_string(),
            ctrl,
            ..Default::default()
        }
    }

    fn probe_app(keymap: Keymap, definitions: Vec<CommandDefinition>) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_ecs::time::TimePlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_feature::RegistryPlugin,
        ))
        .add_message::<vmux_feature::command::CommandInvocation>()
        .init_resource::<PublishedStates>()
        .add_plugins(ShortcutPlugin)
        .add_observer(PublishedStates::record);
        app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));
        app.insert_non_send(Browsers::default());
        app.world_mut().spawn((
            Keymap::default(),
            UiEventPermissions {
                url: ShortcutPlugin::url(),
                owns_subtree: false,
                permissions: &[ShortcutUiState::PERMISSION],
            },
        ));
        for definition in definitions {
            app.world_mut().spawn(definition);
        }
        let page = app
            .world_mut()
            .spawn((
                Shortcuts,
                PageMetadata {
                    url: ShortcutPlugin::url().to_string(),
                    ..Default::default()
                },
                vmux_ecs::UiIpcGeneration(1),
                vmux_ecs::UiIpcNavigationRevision(1),
                vmux_ecs::UiIpcEpoch(1),
                vmux_ecs::UiIpcReady,
            ))
            .id();
        app.world_mut()
            .non_send_mut::<Browsers>()
            .set_externally_hosted(page);
        app.update();
        let mut keymaps = app.world_mut().query::<&mut Keymap>();
        *keymaps.single_mut(app.world_mut()).unwrap() = keymap;
        app.update();
        (app, page)
    }

    fn chord_app() -> (App, Entity) {
        let mut keymap = Keymap::default();
        keymap.register(["stack_close"]);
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
        keymap.extend(
            Source::Settings,
            [Binding {
                shortcut: Shortcut::Chord(prefix, second),
                command: "stack_close".into(),
                when: None,
                repeatable: false,
            }],
        );
        let definitions = vec![CommandDefinition::new(
            "stack_close",
            "Close Stack",
            "Stack",
        )];
        Self::probe_app(keymap, definitions)
    }

    fn latest_state(app: &App, page: Entity) -> ShortcutUiState {
        app.world()
            .resource::<PublishedStates>()
            .0
            .iter()
            .rev()
            .find(|(entity, _)| *entity == page)
            .map(|(_, state)| state.clone())
            .expect("published ShortcutUiState")
    }
}

#[test]
fn probe_waits_for_and_resolves_a_chord() {
    let (mut app, page) = LayoutCommandFixture::chord_app();
    let now = UnixMillis::now().0;

    app.world_mut().trigger(ShortcutProbePress::from((
        page,
        LayoutCommandFixture::stroke("KeyG", true),
        now,
    )));
    app.update();
    assert_eq!(
        *app.world().get::<ProbeMatch>(page).unwrap(),
        ProbeMatch::Pending
    );
    assert_eq!(
        LayoutCommandFixture::latest_state(&app, page).probe_status,
        ShortcutProbeStatus::Pending
    );

    app.world_mut().trigger(ShortcutProbePress::from((
        page,
        LayoutCommandFixture::stroke("KeyX", true),
        now + 500,
    )));
    app.update();
    assert_eq!(
        *app.world().get::<ProbeMatch>(page).unwrap(),
        ProbeMatch::Direct
    );
    assert_eq!(
        LayoutCommandFixture::latest_state(&app, page).probe_status,
        ShortcutProbeStatus::Match(vec!["Stack > Close Stack".to_string()])
    );
}

#[test]
fn probe_restarts_from_a_failed_chord_second_key() {
    let mut keymap = Keymap::default();
    keymap.register(["stack_close", "new"]);
    keymap.chord_timeout_ms = 1_000;
    keymap.extend(
        Source::Settings,
        [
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
            Binding {
                shortcut: Shortcut::Direct(KeyCombo {
                    key: KeyCode::KeyN,
                    modifiers: Modifiers::default(),
                }),
                command: "new".into(),
                when: None,
                repeatable: false,
            },
        ],
    );
    let definitions = vec![
        CommandDefinition::new("stack_close", "Close Stack", "Stack"),
        CommandDefinition::new("new", "New", "Stack"),
    ];
    let (mut app, page) = LayoutCommandFixture::probe_app(keymap, definitions);
    let now = UnixMillis::now().0;

    app.world_mut().trigger(ShortcutProbePress::from((
        page,
        LayoutCommandFixture::stroke("KeyG", true),
        now,
    )));
    app.world_mut().trigger(ShortcutProbePress::from((
        page,
        LayoutCommandFixture::stroke("KeyN", false),
        now + 500,
    )));
    app.update();

    assert_eq!(
        app.world().get::<ProbeSequence>(page).unwrap().0,
        vec![ShortcutStroke {
            code: "KeyN".to_string(),
            label: "N".to_string(),
            ..Default::default()
        }]
    );
    assert_eq!(
        *app.world().get::<ProbeMatch>(page).unwrap(),
        ProbeMatch::Direct
    );
}

#[test]
fn chord_prefix_wins_over_a_direct_binding() {
    let mut keymap = Keymap::default();
    keymap.register(["stack_close", "leader"]);
    keymap.chord_timeout_ms = 1_000;
    let ctrl_b = KeyCombo {
        key: KeyCode::KeyB,
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    };
    keymap.extend(
        Source::Settings,
        [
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
            Binding {
                shortcut: Shortcut::Direct(ctrl_b),
                command: "leader".into(),
                when: None,
                repeatable: false,
            },
        ],
    );
    let definitions = vec![
        CommandDefinition::new("stack_close", "Close Stack", "Stack"),
        CommandDefinition::new("leader", "Leader", "Stack"),
    ];
    let (mut app, page) = LayoutCommandFixture::probe_app(keymap, definitions);
    let now = UnixMillis::now().0;

    app.world_mut().trigger(ShortcutProbePress::from((
        page,
        LayoutCommandFixture::stroke("KeyB", true),
        now,
    )));
    app.update();
    assert_eq!(
        *app.world().get::<ProbeMatch>(page).unwrap(),
        ProbeMatch::Pending
    );

    app.world_mut().trigger(ShortcutProbePress::from((
        page,
        LayoutCommandFixture::stroke("KeyX", false),
        now + 500,
    )));
    app.update();
    assert_eq!(
        *app.world().get::<ProbeMatch>(page).unwrap(),
        ProbeMatch::Direct
    );
    assert_eq!(
        LayoutCommandFixture::latest_state(&app, page).probe_status,
        ShortcutProbeStatus::Match(vec!["Stack > Close Stack".to_string()])
    );
}

#[test]
fn capture_escape_clears_the_current_shortcut() {
    let (mut app, page) = LayoutCommandFixture::chord_app();
    let now = UnixMillis::now().0;

    app.world_mut().trigger(ShortcutProbePress::from((
        page,
        LayoutCommandFixture::stroke("KeyG", true),
        now,
    )));
    app.world_mut().trigger(ShortcutProbePress::from((
        page,
        LayoutCommandFixture::stroke("Escape", false),
        now + 100,
    )));
    app.update();

    assert!(app.world().get::<ProbeSequence>(page).unwrap().0.is_empty());
    assert_eq!(
        *app.world().get::<ProbeMatch>(page).unwrap(),
        ProbeMatch::Idle
    );
}

#[test]
fn pending_probe_expires_in_host_state() {
    let (mut app, page) = LayoutCommandFixture::chord_app();
    let now = UnixMillis::now().0;

    app.world_mut().trigger(ShortcutProbePress::from((
        page,
        LayoutCommandFixture::stroke("KeyG", true),
        now,
    )));
    app.update();
    assert_eq!(
        *app.world().get::<ProbeMatch>(page).unwrap(),
        ProbeMatch::Pending
    );

    app.world_mut().get_mut::<ProbePendingAt>(page).unwrap().0 = Some(now - 2_000);
    app.update();

    assert!(app.world().get::<ProbeSequence>(page).unwrap().0.is_empty());
    assert_eq!(
        *app.world().get::<ProbeMatch>(page).unwrap(),
        ProbeMatch::Idle
    );
    assert_eq!(
        LayoutCommandFixture::latest_state(&app, page).probe_status,
        ShortcutProbeStatus::Idle
    );
}

#[test]
fn projected_groups_include_only_matching_shortcuts() {
    let (mut app, page) = LayoutCommandFixture::chord_app();
    let now = UnixMillis::now().0;

    app.world_mut().trigger(ShortcutProbePress::from((
        page,
        LayoutCommandFixture::stroke("KeyG", true),
        now,
    )));
    app.update();
    let state = LayoutCommandFixture::latest_state(&app, page);

    assert_eq!(state.groups.len(), 1);
    assert_eq!(state.groups[0].entries.len(), 1);
    assert!(state.groups[0].entries[0].shortcuts[0].emphasized);
    assert_eq!(state.probe_status, ShortcutProbeStatus::Pending);
}

#[test]
fn canonical_keymap_updates_reproject_without_retained_catalog() {
    let definitions = LayoutCommandFixture::definitions(true, false);
    let keymap = Keymap::defaults_with(&definitions);
    let (mut app, page) = LayoutCommandFixture::probe_app(keymap, definitions);
    let initial_count = LayoutCommandFixture::latest_state(&app, page).shortcut_count;

    for definition in LayoutCommandFixture::definitions(false, true) {
        app.world_mut().spawn(definition);
    }
    app.update();

    let state = LayoutCommandFixture::latest_state(&app, page);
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
fn projection_lists_hidden_and_visible_shortcuts() {
    let definitions = LayoutCommandFixture::definitions(true, true);
    let keymap = Keymap::defaults_with(&definitions);
    let (app, page) = LayoutCommandFixture::probe_app(keymap, definitions);
    let state = LayoutCommandFixture::latest_state(&app, page);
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
}

#[test]
fn projection_exposes_chords_as_individual_strokes() {
    let definitions = LayoutCommandFixture::definitions(true, false);
    let keymap = Keymap::defaults_with(&definitions);
    let (app, page) = LayoutCommandFixture::probe_app(keymap, definitions);
    let state = LayoutCommandFixture::latest_state(&app, page);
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
    keymap.extend(
        Source::Settings,
        [
            Binding {
                shortcut: Shortcut::Direct(combo),
                command: "close_pane".into(),
                when: When::parse("!chat.selector"),
                repeatable: false,
            },
            Binding {
                shortcut: Shortcut::Direct(combo),
                command: "stack_close".into(),
                when: None,
                repeatable: false,
            },
        ],
    );
    let definitions = vec![
        CommandDefinition::new("close_pane", "Close Pane", "Layout > Pane"),
        CommandDefinition::new("stack_close", "Close Stack", "Layout > Stack"),
    ];
    keymap.register(definitions.iter().map(|definition| definition.id.as_str()));

    let (app, page) = LayoutCommandFixture::probe_app(keymap, definitions);
    let state = LayoutCommandFixture::latest_state(&app, page);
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
fn page_open_spawns_shortcuts_view() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::page::PagePlugin,
        vmux_feature::RegistryPlugin,
    ))
    .add_plugins(ShortcutPlugin);

    let hosted = app
        .world_mut()
        .query::<&HostedPage>()
        .iter(app.world())
        .find(|page| page.url == ShortcutPlugin::url())
        .expect("shortcuts hosted page registered");
    assert_eq!(hosted.title, "Keyboard Shortcuts");

    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((
        vmux_ecs::page::HostsPage,
        PageMetadata {
            url: ShortcutPlugin::url().to_string(),
            title: "Keyboard Shortcuts".to_string(),
            ..Default::default()
        },
        ChildOf(stack),
    ));
    app.update();

    let title = app
        .world_mut()
        .query_filtered::<&PageMetadata, With<Shortcuts>>()
        .single(app.world())
        .expect("shortcuts webview tagged")
        .title
        .clone();
    assert_eq!(title, "Keyboard Shortcuts");
}

#[test]
fn old_cheatsheet_urls_open_the_shortcuts_page() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::page::PagePlugin,
        vmux_feature::RegistryPlugin,
    ))
    .add_plugins(ShortcutPlugin);
    let navigation = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation(navigation)).id();
    let mut spawned = false;
    app.add_systems(
        Update,
        (move |mut commands: Commands| {
            if !spawned {
                spawned = true;
                commands.spawn(PageOpenTask {
                    id: navigation,
                    stack,
                    url: "vmux://cheatsheet/".to_string(),
                    request_id: None,
                });
            }
        })
        .in_set(PageOpenSet::ResolveTarget),
    );

    app.update();

    let task = app
        .world_mut()
        .query::<&PageOpenTask>()
        .single(app.world())
        .expect("normalized PageOpenTask");
    assert_eq!(task.url, ShortcutPlugin::url());
}

#[test]
fn focused_live_shortcuts_view_automatically_owns_capture() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_feature::RegistryPlugin,
    ))
    .add_plugins(ShortcutPlugin);
    let window = app
        .world_mut()
        .spawn(Window {
            focused: true,
            visible: true,
            ..Default::default()
        })
        .id();
    let root = app.world_mut().spawn(WindowHost(window)).id();
    let stack = app.world_mut().spawn(ChildOf(root)).id();
    let page = app.world_mut().spawn((Shortcuts, ChildOf(stack))).id();
    app.world_mut()
        .spawn(LocalActiveStackBundle::from(ActiveStack {
            stack: Some(stack),
            ..Default::default()
        }));

    app.update();
    assert!(app.world().entity(page).contains::<NativeKeyCapture>());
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
        app.world().get::<ProbeSequence>(page).unwrap().0,
        vec![ShortcutStroke {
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
        .resource_mut::<Messages<CloseStackRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(closes.len(), 1);
    assert_eq!(closes[0].stack, stack);
    app.world_mut().get_mut::<Window>(window).unwrap().focused = false;
    app.update();
    assert!(!app.world().entity(page).contains::<NativeKeyCapture>());
    app.world_mut().get_mut::<Window>(window).unwrap().focused = true;
    app.update();
    assert!(app.world().entity(page).contains::<NativeKeyCapture>());
    app.world_mut().despawn(page);
    app.update();
    assert!(
        app.world_mut()
            .query_filtered::<Entity, With<NativeKeyCapture>>()
            .iter(app.world())
            .next()
            .is_none()
    );
}

#[test]
fn tab_capture_release_persists_until_focus_leaves_and_returns() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_feature::RegistryPlugin,
    ))
    .add_plugins(ShortcutPlugin);
    let window = app
        .world_mut()
        .spawn(Window {
            focused: true,
            visible: true,
            ..Default::default()
        })
        .id();
    let root = app.world_mut().spawn(WindowHost(window)).id();
    let stack = app.world_mut().spawn(ChildOf(root)).id();
    let page = app.world_mut().spawn((Shortcuts, ChildOf(stack))).id();
    app.world_mut()
        .spawn(LocalActiveStackBundle::from(ActiveStack {
            stack: Some(stack),
            ..Default::default()
        }));

    app.update();
    assert!(app.world().entity(page).contains::<NativeKeyCapture>());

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
            pressed_at_ms: 1,
        });
    app.update();
    assert!(!app.world().entity(page).contains::<NativeKeyCapture>());

    app.update();
    app.update();
    assert!(!app.world().entity(page).contains::<NativeKeyCapture>());

    app.world_mut().get_mut::<Window>(window).unwrap().focused = false;
    app.update();
    assert!(!app.world().entity(page).contains::<NativeKeyCapture>());

    app.world_mut().get_mut::<Window>(window).unwrap().focused = true;
    app.update();
    assert!(app.world().entity(page).contains::<NativeKeyCapture>());
}
