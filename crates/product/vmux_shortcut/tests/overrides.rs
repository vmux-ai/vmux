use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::keyboard::KeyCode;
use rkyv::rancor;
use vmux_api::{BinEvent, UiEventPermissions, UiState as UiStateContract, UiStateFrame};
use vmux_cef::prelude::Browsers;
use vmux_ecs::page::{HostsPage, PagePlugin};
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{PageMetadata, UiEvent};
use vmux_i18n::Locale;
use vmux_manifest::command::{
    CommandDefinition, CommandInvocation, CommandShortcut, KeyCombo, Keymap, Modifiers,
    ResolvedLocale,
};
use vmux_shortcut::{
    ClearShortcutRequest, GLOBAL_HOTKEY_SCOPE, GlobalHotkeyBinding, GlobalHotkeyBindings,
    RebindShortcutRequest, ResetAllShortcutsRequest, ResetShortcutRequest, ShortcutConflict,
    ShortcutOverridesDocument, ShortcutPlugin, ShortcutRebindTarget, ShortcutRebindTargetRequest,
    ShortcutStroke, ShortcutUiState,
};
use vmux_store::{DocumentStoreConfig, DocumentStorePhase, DocumentStoreState};

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(0);

struct TempTestDir(PathBuf);

impl TempTestDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("{prefix}-{}-{id}", process::id()));
        fs::create_dir_all(&dir).expect("create test directory");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Resource, Default)]
struct PublishedStates(Vec<(Entity, ShortcutUiState)>);

fn record_published(trigger: On<vmux_ecs::UiEmitEvent>, mut published: ResMut<PublishedStates>) {
    if trigger.id != ShortcutUiState::id() {
        return;
    }
    let Ok(frame) = rkyv::from_bytes::<
        UiStateFrame<ShortcutUiState, <ShortcutUiState as UiStateContract>::Update>,
        rancor::Error,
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

struct OverridesFixture;

impl OverridesFixture {
    fn definitions() -> Vec<CommandDefinition> {
        let mut close_pane = CommandDefinition::new("close_pane", "Close Pane", "Layout > Pane");
        close_pane.shortcuts.push(CommandShortcut {
            chord: true,
            key: "Ctrl+b, x".into(),
            when: None,
            repeatable: false,
        });
        vec![
            close_pane,
            CommandDefinition::new("open_in_new_tab", "Open in New Tab", "Layout > Tab")
                .direct("Super+t"),
            CommandDefinition::new("editor_action", "Editor Action", "Editor")
                .direct_when("Super+k", Some("editor")),
            CommandDefinition::new("terminal_action", "Terminal Action", "Terminal")
                .direct_when("Super+k", Some("terminal")),
        ]
    }

    fn app(store_path: Option<PathBuf>) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            TimePlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_manifest::RegistryPlugin,
        ))
        .add_message::<CommandInvocation>()
        .init_resource::<PublishedStates>()
        .add_plugins(ShortcutPlugin)
        .add_observer(record_published);
        app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));

        if let Some(path) = store_path {
            let world = app.world_mut();
            let mut config = world
                .query::<&mut DocumentStoreConfig<ShortcutOverridesDocument>>()
                .single_mut(world)
                .unwrap();
            config.path = Some(path);
            config.debounce = Duration::ZERO;
        }

        app.insert_non_send(Browsers::default());
        app.world_mut().spawn((
            Keymap::default(),
            UiEventPermissions {
                url: ShortcutPlugin::url(),
                owns_subtree: false,
                permissions: &[ShortcutUiState::PERMISSION],
            },
        ));
        for definition in Self::definitions() {
            app.world_mut().spawn(definition);
        }
        let page = app
            .world_mut()
            .spawn((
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

        app.world_mut().spawn(vmux_contract::PageOpenTask {
            id: vmux_ecs::PageOpenId::new(),
            stack: page,
            url: ShortcutPlugin::url().to_string(),
            request_id: None,
        });
        app.update();
        (app, page)
    }

    fn app_with_page(store_path: Option<PathBuf>) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            TimePlugin,
            vmux_ecs::UiIpcPlugin,
            PagePlugin,
            vmux_manifest::RegistryPlugin,
        ))
        .add_message::<CommandInvocation>()
        .init_resource::<PublishedStates>()
        .add_plugins(ShortcutPlugin)
        .add_observer(record_published);
        app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));

        if let Some(path) = store_path {
            let world = app.world_mut();
            let mut config = world
                .query::<&mut DocumentStoreConfig<ShortcutOverridesDocument>>()
                .single_mut(world)
                .unwrap();
            config.path = Some(path);
            config.debounce = Duration::ZERO;
        }

        app.insert_non_send(Browsers::default());
        app.world_mut().spawn((
            Keymap::default(),
            UiEventPermissions {
                url: ShortcutPlugin::url(),
                owns_subtree: false,
                permissions: &[ShortcutUiState::PERMISSION],
            },
        ));
        for definition in Self::definitions() {
            app.world_mut().spawn(definition);
        }
        let stack = app.world_mut().spawn_empty().id();
        let page = app
            .world_mut()
            .spawn((
                HostsPage,
                PageMetadata {
                    url: ShortcutPlugin::url().to_string(),
                    title: "Keyboard Shortcuts".to_string(),
                    ..Default::default()
                },
                ChildOf(stack),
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
        app.world_mut().trigger(vmux_ecs::UiPageReady { page });
        app.update();
        (app, page)
    }

    fn wait_until(app: &mut App, predicate: impl Fn(&World) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            app.update();
            if predicate(app.world()) {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out waiting for document store condition");
    }

    fn doc_state(world: &World) -> &DocumentStoreState<ShortcutOverridesDocument> {
        world
            .iter_entities()
            .find_map(|entity| entity.get::<DocumentStoreState<ShortcutOverridesDocument>>())
            .expect("DocumentStoreState<ShortcutOverridesDocument>")
    }

    fn wait_ready(app: &mut App) {
        Self::wait_until(app, |world| {
            Self::doc_state(world).phase == DocumentStorePhase::Ready
        });
    }

    fn wait_saved(app: &mut App, previous_revision: u64) -> u64 {
        Self::wait_until(app, |world| {
            let state = Self::doc_state(world);
            !state.dirty && !state.saving && state.saved_revision > previous_revision
        });
        Self::doc_state(app.world()).saved_revision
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

    fn keymap(app: &mut App) -> Keymap {
        let world = app.world_mut();
        let mut keymaps = world.query::<&Keymap>();
        keymaps.single(world).expect("single keymap").clone()
    }

    fn stroke(code: &str, ctrl: bool, shift: bool, super_key: bool) -> ShortcutStroke {
        ShortcutStroke {
            code: code.to_string(),
            label: code.to_string(),
            ctrl,
            shift,
            alt: false,
            super_key,
        }
    }
}

#[test]
fn rebind_updates_live_keymap_in_same_frame_and_persists_across_reload() {
    let dir = TempTestDir::new("vmux-shortcut-persist");
    let store_path = dir.path().join("shortcuts.ron");

    let (mut app, page) = OverridesFixture::app_with_page(Some(store_path.clone()));
    OverridesFixture::wait_ready(&mut app);

    app.world_mut().trigger(UiEvent {
        page,
        payload: RebindShortcutRequest {
            command_id: "close_pane".to_string(),
            strokes: vec![OverridesFixture::stroke("KeyK", true, true, false)],
            scope: None,
        },
    });
    app.update();

    let keymap = OverridesFixture::keymap(&mut app);
    let rebound_combo = KeyCombo {
        key: KeyCode::KeyK,
        modifiers: Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
    };
    let old_prefix = KeyCombo {
        key: KeyCode::KeyB,
        modifiers: Modifiers {
            ctrl: true,
            ..Default::default()
        },
    };
    let old_second = KeyCombo {
        key: KeyCode::KeyX,
        modifiers: Modifiers::default(),
    };
    assert_eq!(
        keymap.direct(&rebound_combo),
        Some("close_pane".to_string())
    );
    assert_eq!(keymap.chord(&old_prefix, &old_second), None);

    let state = OverridesFixture::latest_state(&app, page);
    assert_eq!(state.customized_count, 1);
    let entry = state
        .groups
        .iter()
        .flat_map(|group| &group.entries)
        .find(|entry| entry.id == "close_pane")
        .expect("close_pane entry");
    assert!(entry.is_customized);
    assert_eq!(entry.default_chord.as_deref(), Some("⌃B, X"));
    assert_eq!(entry.shortcuts.len(), 1);
    assert_eq!(entry.shortcuts[0].label, "⌃⇧K");

    let saved_rev = OverridesFixture::wait_saved(&mut app, 0);
    assert!(saved_rev >= 1);
    assert!(store_path.exists());

    let (mut reloaded_app, reloaded_page) = OverridesFixture::app_with_page(Some(store_path));
    OverridesFixture::wait_ready(&mut reloaded_app);
    reloaded_app.update();

    let reloaded_keymap = OverridesFixture::keymap(&mut reloaded_app);
    assert_eq!(
        reloaded_keymap.direct(&rebound_combo),
        Some("close_pane".to_string())
    );
    assert_eq!(reloaded_keymap.chord(&old_prefix, &old_second), None);

    let reloaded_state = OverridesFixture::latest_state(&reloaded_app, reloaded_page);
    assert_eq!(reloaded_state.customized_count, 1);
}

#[test]
fn corrupt_overrides_file_recovers_with_backup_and_keeps_defaults() {
    let dir = TempTestDir::new("vmux-shortcut-corrupt");
    let store_path = dir.path().join("shortcuts.ron");
    fs::write(&store_path, "not valid ron {{{{").expect("write corrupt file");

    let (mut app, _) = OverridesFixture::app(Some(store_path));
    OverridesFixture::wait_ready(&mut app);
    app.update();

    let store_state = OverridesFixture::doc_state(app.world());
    let backup = store_state
        .last_backup
        .as_ref()
        .expect("corrupt backup path recorded");
    assert!(backup.exists());

    let keymap = OverridesFixture::keymap(&mut app);
    let super_t = KeyCombo {
        key: KeyCode::KeyT,
        modifiers: Modifiers {
            super_key: true,
            ..Default::default()
        },
    };
    assert_eq!(keymap.direct(&super_t), Some("open_in_new_tab".to_string()));
}

#[test]
fn conflict_detection_reports_same_scope_and_ignores_cross_scope() {
    let (mut app, page) = OverridesFixture::app_with_page(None);
    let initial = OverridesFixture::latest_state(&app, page);
    assert!(
        initial.conflicts.is_empty(),
        "editor and terminal sharing Super+K across scopes must not conflict"
    );

    app.world_mut().trigger(UiEvent {
        page,
        payload: RebindShortcutRequest {
            command_id: "close_pane".to_string(),
            strokes: vec![OverridesFixture::stroke("KeyT", false, false, true)],
            scope: None,
        },
    });
    app.update();

    let conflicted = OverridesFixture::latest_state(&app, page);
    assert!(conflicted.conflicts.contains(&ShortcutConflict {
        command_id: "close_pane".to_string(),
        chord: "⌘T".to_string(),
        scope: None,
    }));
    assert!(conflicted.conflicts.contains(&ShortcutConflict {
        command_id: "open_in_new_tab".to_string(),
        chord: "⌘T".to_string(),
        scope: None,
    }));

    let close_entry = conflicted
        .groups
        .iter()
        .flat_map(|group| &group.entries)
        .find(|entry| entry.id == "close_pane")
        .expect("close_pane entry");
    assert_eq!(
        close_entry.conflicts,
        vec![ShortcutConflict {
            command_id: "open_in_new_tab".to_string(),
            chord: "⌘T".to_string(),
            scope: None,
        }]
    );

    app.world_mut().trigger(UiEvent {
        page,
        payload: RebindShortcutRequest {
            command_id: "close_pane".to_string(),
            strokes: vec![OverridesFixture::stroke("KeyK", false, false, true)],
            scope: Some("editor".to_string()),
        },
    });
    app.update();

    let scoped_state = OverridesFixture::latest_state(&app, page);
    let editor_entry = scoped_state
        .groups
        .iter()
        .flat_map(|group| &group.entries)
        .find(|entry| entry.id == "editor_action")
        .expect("editor_action entry");
    let terminal_entry = scoped_state
        .groups
        .iter()
        .flat_map(|group| &group.entries)
        .find(|entry| entry.id == "terminal_action")
        .expect("terminal_action entry");
    assert_eq!(
        editor_entry.conflicts,
        vec![ShortcutConflict {
            command_id: "close_pane".to_string(),
            chord: "⌘K".to_string(),
            scope: Some("editor".to_string()),
        }]
    );
    assert!(terminal_entry.conflicts.is_empty());
}

#[test]
fn clear_reset_single_and_reset_all_restore_exact_defaults() {
    let (mut app, page) = OverridesFixture::app_with_page(None);
    let baseline = OverridesFixture::keymap(&mut app);

    app.world_mut().trigger(UiEvent {
        page,
        payload: ClearShortcutRequest {
            command_id: "close_pane".to_string(),
            scope: None,
        },
    });
    app.update();

    let cleared_state = OverridesFixture::latest_state(&app, page);
    assert_eq!(cleared_state.customized_count, 1);
    let close_entry = cleared_state
        .groups
        .iter()
        .flat_map(|group| &group.entries)
        .find(|entry| entry.id == "close_pane")
        .expect("cleared entry remains visible for rebinding or reset");
    assert!(close_entry.shortcuts.is_empty());
    assert!(close_entry.is_customized);
    assert_eq!(close_entry.default_chord.as_deref(), Some("⌃B, X"));

    app.world_mut().trigger(UiEvent {
        page,
        payload: RebindShortcutRequest {
            command_id: "open_in_new_tab".to_string(),
            strokes: vec![OverridesFixture::stroke("KeyT", true, true, false)],
            scope: None,
        },
    });
    app.update();
    assert_eq!(
        OverridesFixture::latest_state(&app, page).customized_count,
        2
    );

    app.world_mut().trigger(UiEvent {
        page,
        payload: ResetShortcutRequest {
            command_id: "close_pane".to_string(),
            scope: None,
        },
    });
    app.update();

    let after_single_reset = OverridesFixture::latest_state(&app, page);
    assert_eq!(after_single_reset.customized_count, 1);
    let close_restored = after_single_reset
        .groups
        .iter()
        .flat_map(|group| &group.entries)
        .find(|entry| entry.id == "close_pane")
        .expect("close_pane entry");
    assert!(!close_restored.is_customized);
    assert_eq!(close_restored.shortcuts.len(), 1);
    assert_eq!(close_restored.shortcuts[0].label, "⌃B, X");

    app.world_mut().trigger(UiEvent {
        page,
        payload: ResetAllShortcutsRequest,
    });
    app.update();

    let after_reset_all = OverridesFixture::latest_state(&app, page);
    assert_eq!(after_reset_all.customized_count, 0);
    assert!(after_reset_all.conflicts.is_empty());
    assert_eq!(OverridesFixture::keymap(&mut app), baseline);
}

#[test]
fn rebind_recording_target_projects_to_ui_state_and_clears_on_commit() {
    let (mut app, page) = OverridesFixture::app_with_page(None);
    let target = ShortcutRebindTarget {
        command_id: "close_pane".to_string(),
        scope: None,
    };

    app.world_mut().trigger(UiEvent {
        page,
        payload: ShortcutRebindTargetRequest {
            target: Some(target.clone()),
        },
    });
    app.update();
    assert_eq!(
        OverridesFixture::latest_state(&app, page).recording_target,
        Some(target)
    );

    app.world_mut().trigger(UiEvent {
        page,
        payload: RebindShortcutRequest {
            command_id: "close_pane".to_string(),
            strokes: vec![OverridesFixture::stroke("KeyM", true, true, false)],
            scope: None,
        },
    });
    app.update();
    let after = OverridesFixture::latest_state(&app, page);
    assert_eq!(after.recording_target, None);
    assert_eq!(after.customized_count, 1);
}

#[test]
fn global_hotkey_bindings_project_live_rebinds_clears_and_cross_scope_conflicts() {
    let (mut app, page) = OverridesFixture::app_with_page(None);
    app.world_mut().spawn(
        CommandDefinition::new(
            "vmux.desktop.inspect_overlay.toggle",
            "Toggle Inspect Overlay",
            "Global",
        )
        .direct_when("Ctrl+Alt+F12", Some(GLOBAL_HOTKEY_SCOPE)),
    );
    app.world_mut().spawn(
        CommandDefinition::new("git_refresh", "Refresh Repository", "Git > Files")
            .direct_when("r", Some("page == git")),
    );
    app.world_mut().spawn(
        CommandDefinition::new("vault_refresh", "Refresh Vault", "Vault")
            .direct_when("r", Some("page == vault")),
    );
    app.world_mut().spawn(
        CommandDefinition::new("global_launcher", "Global Launcher", "Global")
            .direct_when("Alt+Space", Some(GLOBAL_HOTKEY_SCOPE)),
    );
    app.update();

    let initial_globals = app
        .world_mut()
        .query::<&GlobalHotkeyBindings>()
        .single(app.world())
        .unwrap()
        .clone();
    assert_eq!(
        initial_globals.bindings,
        vec![
            GlobalHotkeyBinding {
                command_id: "global_launcher".to_string(),
                chord: "Alt+Space".to_string(),
            },
            GlobalHotkeyBinding {
                command_id: "vmux.desktop.inspect_overlay.toggle".to_string(),
                chord: "Ctrl+Alt+F12".to_string(),
            },
        ]
    );
    let initial_state = OverridesFixture::latest_state(&app, page);
    assert!(
        initial_state.conflicts.is_empty(),
        "page == git and page == vault sharing `r` must not conflict"
    );

    app.world_mut().trigger(UiEvent {
        page,
        payload: RebindShortcutRequest {
            command_id: "vmux.desktop.inspect_overlay.toggle".to_string(),
            strokes: vec![ShortcutStroke {
                code: "Space".to_string(),
                label: "Space".to_string(),
                ctrl: false,
                shift: false,
                alt: true,
                super_key: false,
            }],
            scope: Some(GLOBAL_HOTKEY_SCOPE.to_string()),
        },
    });
    app.update();

    let rebound_globals = app
        .world_mut()
        .query::<&GlobalHotkeyBindings>()
        .single(app.world())
        .unwrap()
        .clone();
    assert_eq!(
        rebound_globals.bindings,
        vec![
            GlobalHotkeyBinding {
                command_id: "global_launcher".to_string(),
                chord: "Alt+Space".to_string(),
            },
            GlobalHotkeyBinding {
                command_id: "vmux.desktop.inspect_overlay.toggle".to_string(),
                chord: "Alt+Space".to_string(),
            },
        ]
    );
    let conflict_state = OverridesFixture::latest_state(&app, page);
    assert!(conflict_state.conflicts.contains(&ShortcutConflict {
        command_id: "vmux.desktop.inspect_overlay.toggle".to_string(),
        chord: "⌥Space".to_string(),
        scope: Some(GLOBAL_HOTKEY_SCOPE.to_string()),
    }));

    app.world_mut().trigger(UiEvent {
        page,
        payload: ClearShortcutRequest {
            command_id: "vmux.desktop.inspect_overlay.toggle".to_string(),
            scope: Some(GLOBAL_HOTKEY_SCOPE.to_string()),
        },
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&GlobalHotkeyBindings>()
            .single(app.world())
            .unwrap()
            .bindings,
        vec![GlobalHotkeyBinding {
            command_id: "global_launcher".to_string(),
            chord: "Alt+Space".to_string(),
        }]
    );

    app.world_mut().trigger(UiEvent {
        page,
        payload: ResetShortcutRequest {
            command_id: "vmux.desktop.inspect_overlay.toggle".to_string(),
            scope: Some(GLOBAL_HOTKEY_SCOPE.to_string()),
        },
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&GlobalHotkeyBindings>()
            .single(app.world())
            .unwrap()
            .bindings,
        vec![
            GlobalHotkeyBinding {
                command_id: "global_launcher".to_string(),
                chord: "Alt+Space".to_string(),
            },
            GlobalHotkeyBinding {
                command_id: "vmux.desktop.inspect_overlay.toggle".to_string(),
                chord: "Ctrl+Alt+F12".to_string(),
            },
        ]
    );
}
