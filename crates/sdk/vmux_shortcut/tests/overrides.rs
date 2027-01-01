#![cfg(feature = "host")]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, TaskPoolPlugin};
use bevy_ecs::prelude::*;
use bevy_input::keyboard::KeyCode;
use vmux_ecs::UiIpcPlugin;
use vmux_ecs::time::TimePlugin;
use vmux_i18n::Locale;
use vmux_manifest::RegistryPlugin;
use vmux_manifest::command::{
    CommandDefinition, CommandInvocation, CommandShortcut, KeyCombo, Keymap, Modifiers,
    ResolvedLocale,
};
use vmux_shortcut::{
    CatalogSnapshot, CatalogView, ClearRequest, Conflict, GLOBAL_HOTKEY_SCOPE, GlobalHotkeyBinding,
    GlobalHotkeyBindings, OverridesDocument, RebindRequest, RebindTarget, RebindTargetRequest,
    ResetAllRequest, ResetRequest, ShortcutPlugin, Stroke,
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

struct OverridesFixture;

impl OverridesFixture {
    fn direct_def(
        id: &str,
        label: &str,
        group: &str,
        key: &str,
        when: Option<&str>,
    ) -> CommandDefinition {
        CommandDefinition {
            id: id.into(),
            label: label.into(),
            group: group.into(),
            shortcuts: vec![CommandShortcut {
                chord: false,
                key: key.into(),
                when: when.map(str::to_string),
                repeatable: false,
            }],
            ..Default::default()
        }
    }

    fn definitions() -> Vec<CommandDefinition> {
        let mut close_pane = CommandDefinition {
            id: "close_pane".into(),
            label: "Close Pane".into(),
            group: "Layout > Pane".into(),
            ..Default::default()
        };
        close_pane.shortcuts.push(CommandShortcut {
            chord: true,
            key: "Ctrl+b, x".into(),
            when: None,
            repeatable: false,
        });
        vec![
            close_pane,
            Self::direct_def(
                "open_in_new_tab",
                "Open in New Tab",
                "Layout > Tab",
                "Super+t",
                None,
            ),
            Self::direct_def(
                "editor_action",
                "Editor Action",
                "Editor",
                "Super+k",
                Some("editor"),
            ),
            Self::direct_def(
                "terminal_action",
                "Terminal Action",
                "Terminal",
                "Super+k",
                Some("terminal"),
            ),
        ]
    }

    fn app(store_path: Option<PathBuf>) -> (App, Entity) {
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

        if let Some(path) = store_path {
            let world = app.world_mut();
            let mut config = world
                .query::<&mut DocumentStoreConfig<OverridesDocument>>()
                .single_mut(world)
                .unwrap();
            config.path = Some(path);
            config.debounce = Duration::ZERO;
        }

        app.world_mut().spawn(Keymap::default());
        for definition in Self::definitions() {
            app.world_mut().spawn(definition);
        }
        let view = app.world_mut().spawn(CatalogView).id();
        app.update();
        (app, view)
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

    fn doc_state(world: &World) -> &DocumentStoreState<OverridesDocument> {
        world
            .iter_entities()
            .find_map(|entity| entity.get::<DocumentStoreState<OverridesDocument>>())
            .expect("DocumentStoreState<OverridesDocument>")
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

    fn latest_state(app: &App, view: Entity) -> CatalogSnapshot {
        app.world()
            .get::<CatalogSnapshot>(view)
            .cloned()
            .expect("CatalogSnapshot")
    }

    fn keymap(app: &mut App) -> Keymap {
        let world = app.world_mut();
        let mut keymaps = world.query::<&Keymap>();
        keymaps.single(world).expect("single keymap").clone()
    }

    fn stroke(code: &str, ctrl: bool, shift: bool, super_key: bool) -> Stroke {
        Stroke {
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

    let (mut app, view) = OverridesFixture::app(Some(store_path.clone()));
    OverridesFixture::wait_ready(&mut app);

    app.world_mut().write_message(RebindRequest {
        target: Some(view),
        command_id: "close_pane".to_string(),
        strokes: vec![OverridesFixture::stroke("KeyK", true, true, false)],
        scope: None,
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
        vmux_manifest::command::DirectCommand::from((&keymap, &rebound_combo)).0,
        Some("close_pane".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ChordLookup::from((&keymap, old_prefix, old_second)).0,
        None
    );

    let state = OverridesFixture::latest_state(&app, view);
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

    let (mut reloaded_app, reloaded_view) = OverridesFixture::app(Some(store_path));
    OverridesFixture::wait_ready(&mut reloaded_app);
    reloaded_app.update();

    let reloaded_keymap = OverridesFixture::keymap(&mut reloaded_app);
    assert_eq!(
        vmux_manifest::command::DirectCommand::from((&reloaded_keymap, &rebound_combo)).0,
        Some("close_pane".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ChordLookup::from((&reloaded_keymap, old_prefix, old_second)).0,
        None
    );

    let reloaded_state = OverridesFixture::latest_state(&reloaded_app, reloaded_view);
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
    assert_eq!(
        vmux_manifest::command::DirectCommand::from((&keymap, &super_t)).0,
        Some("open_in_new_tab".to_string())
    );
}

#[test]
fn conflict_detection_reports_same_scope_and_ignores_cross_scope() {
    let (mut app, view) = OverridesFixture::app(None);
    let initial = OverridesFixture::latest_state(&app, view);
    assert!(
        initial.conflicts.is_empty(),
        "editor and terminal sharing Super+K across scopes must not conflict"
    );

    app.world_mut().write_message(RebindRequest {
        target: Some(view),
        command_id: "close_pane".to_string(),
        strokes: vec![OverridesFixture::stroke("KeyT", false, false, true)],
        scope: None,
    });
    app.update();

    let conflicted = OverridesFixture::latest_state(&app, view);
    assert!(conflicted.conflicts.contains(&Conflict {
        command_id: "close_pane".to_string(),
        chord: "⌘T".to_string(),
        scope: None,
    }));
    assert!(conflicted.conflicts.contains(&Conflict {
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
        vec![Conflict {
            command_id: "open_in_new_tab".to_string(),
            chord: "⌘T".to_string(),
            scope: None,
        }]
    );

    app.world_mut().write_message(RebindRequest {
        target: Some(view),
        command_id: "close_pane".to_string(),
        strokes: vec![OverridesFixture::stroke("KeyK", false, false, true)],
        scope: Some("editor".to_string()),
    });
    app.update();

    let scoped_state = OverridesFixture::latest_state(&app, view);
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
        vec![Conflict {
            command_id: "close_pane".to_string(),
            chord: "⌘K".to_string(),
            scope: Some("editor".to_string()),
        }]
    );
    assert!(terminal_entry.conflicts.is_empty());
}

#[test]
fn clear_reset_single_and_reset_all_restore_exact_defaults() {
    let (mut app, view) = OverridesFixture::app(None);
    let baseline = OverridesFixture::keymap(&mut app);

    app.world_mut().write_message(ClearRequest {
        command_id: "close_pane".to_string(),
        scope: None,
    });
    app.update();

    let cleared_state = OverridesFixture::latest_state(&app, view);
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

    app.world_mut().write_message(RebindRequest {
        target: Some(view),
        command_id: "open_in_new_tab".to_string(),
        strokes: vec![OverridesFixture::stroke("KeyT", true, true, false)],
        scope: None,
    });
    app.update();
    assert_eq!(
        OverridesFixture::latest_state(&app, view).customized_count,
        2
    );

    app.world_mut().write_message(ResetRequest {
        command_id: "close_pane".to_string(),
        scope: None,
    });
    app.update();

    let after_single_reset = OverridesFixture::latest_state(&app, view);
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

    app.world_mut().write_message(ResetAllRequest);
    app.update();

    let after_reset_all = OverridesFixture::latest_state(&app, view);
    assert_eq!(after_reset_all.customized_count, 0);
    assert!(after_reset_all.conflicts.is_empty());
    assert_eq!(OverridesFixture::keymap(&mut app), baseline);
}

#[test]
fn rebind_recording_target_projects_to_snapshot_and_clears_on_commit() {
    let (mut app, view) = OverridesFixture::app(None);
    let target = RebindTarget {
        command_id: "close_pane".to_string(),
        scope: None,
    };

    app.world_mut().write_message(RebindTargetRequest {
        view,
        target: Some(target.clone()),
    });
    app.update();
    assert_eq!(
        OverridesFixture::latest_state(&app, view).recording_target,
        Some(target)
    );

    app.world_mut().write_message(RebindRequest {
        target: Some(view),
        command_id: "close_pane".to_string(),
        strokes: vec![OverridesFixture::stroke("KeyM", true, true, false)],
        scope: None,
    });
    app.update();
    let after = OverridesFixture::latest_state(&app, view);
    assert_eq!(after.recording_target, None);
    assert_eq!(after.customized_count, 1);
}

#[test]
fn global_hotkey_bindings_project_live_rebinds_clears_and_cross_scope_conflicts() {
    let (mut app, view) = OverridesFixture::app(None);
    app.world_mut().spawn(OverridesFixture::direct_def(
        "vmux.desktop.inspect_overlay.toggle",
        "Toggle Inspect Overlay",
        "Global",
        "Ctrl+Alt+F12",
        Some(GLOBAL_HOTKEY_SCOPE),
    ));
    app.world_mut().spawn(OverridesFixture::direct_def(
        "git_refresh",
        "Refresh Repository",
        "Git > Files",
        "r",
        Some("page == git"),
    ));
    app.world_mut().spawn(OverridesFixture::direct_def(
        "vault_refresh",
        "Refresh Vault",
        "Vault",
        "r",
        Some("page == vault"),
    ));
    app.world_mut().spawn(OverridesFixture::direct_def(
        "global_launcher",
        "Global Launcher",
        "Global",
        "Alt+Space",
        Some(GLOBAL_HOTKEY_SCOPE),
    ));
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
    let initial_state = OverridesFixture::latest_state(&app, view);
    assert!(
        initial_state.conflicts.is_empty(),
        "page == git and page == vault sharing `r` must not conflict"
    );

    app.world_mut().write_message(RebindRequest {
        target: Some(view),
        command_id: "vmux.desktop.inspect_overlay.toggle".to_string(),
        strokes: vec![Stroke {
            code: "Space".to_string(),
            label: "Space".to_string(),
            ctrl: false,
            shift: false,
            alt: true,
            super_key: false,
        }],
        scope: Some(GLOBAL_HOTKEY_SCOPE.to_string()),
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
    let conflict_state = OverridesFixture::latest_state(&app, view);
    assert!(conflict_state.conflicts.contains(&Conflict {
        command_id: "vmux.desktop.inspect_overlay.toggle".to_string(),
        chord: "⌥Space".to_string(),
        scope: Some(GLOBAL_HOTKEY_SCOPE.to_string()),
    }));

    app.world_mut().write_message(ClearRequest {
        command_id: "vmux.desktop.inspect_overlay.toggle".to_string(),
        scope: Some(GLOBAL_HOTKEY_SCOPE.to_string()),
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

    app.world_mut().write_message(ResetRequest {
        command_id: "vmux.desktop.inspect_overlay.toggle".to_string(),
        scope: Some(GLOBAL_HOTKEY_SCOPE.to_string()),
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
