#![cfg(feature = "host")]

use std::fs;
use std::ops::Range;
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::App;
use vmux_api::editor::KeymapKind;
use vmux_cef::prelude::Browsers;
use vmux_ecs::page::{HostHistoryTraversed, PagePlugin};
use vmux_ecs::time::TimePlugin as EcsTimePlugin;
use vmux_ecs::watch::{FileWatchBatch, FileWatchReconciled};
use vmux_editor::edit::buffer::TextBuffer;
use vmux_editor::edit::document::{Carets, Revision};
use vmux_editor::fold::{FoldRegion, FoldState};
use vmux_editor::{EditorPlugin, EditorSettings, FileView};
use vmux_manifest::command::{
    Binding, CommandDefinition, CommandInvocation, CommandRuntimePlugin, KeyCombo, KeyContext,
    Keymap, Shortcut, Source, When,
};
use vmux_manifest::settings::SettingsSection;
use vmux_tool::io::ObservationIoPlugin;

fn editor_shortcut_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        EcsTimePlugin,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        vmux_manifest::RegistryPlugin,
        CommandRuntimePlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        vmux_lsp::LspPlugin,
        EditorPlugin,
    ))
    .add_message::<vmux_contract::ColorSchemeChanged>()
    .add_message::<FileWatchBatch>()
    .add_message::<FileWatchReconciled>()
    .add_message::<HostHistoryTraversed>();
    app.world_mut().insert_non_send(Browsers::default());
    app.finish();
    app.cleanup();
    app.update();
    app
}

fn build_keymap(app: &mut App) -> Keymap {
    let definitions = app
        .world_mut()
        .query::<&CommandDefinition>()
        .iter(app.world())
        .cloned()
        .collect::<Vec<_>>();
    Keymap::from(&definitions)
}

#[test]
fn editor_manifest_registers_vscode_and_lsp_shortcuts_with_scope_isolation_and_zero_conflicts() {
    let mut app = editor_shortcut_app();
    let keymap = build_keymap(&mut app);

    assert!(
        Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap).is_empty(),
        "default editor shortcuts must have zero conflicts: {:?}",
        Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap)
    );

    let dir_context: KeyContext = ["files"].into_iter().map(str::to_string).collect();
    let vim_context: KeyContext = ["files", "files.editor"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let vscode_context: KeyContext = ["files", "files.editor", "files.editor.vscode"]
        .into_iter()
        .map(str::to_string)
        .collect();

    for (combo, expected_id) in [
        ("Super+s", "editor_save"),
        ("Super+z", "editor_undo"),
        ("Super+Shift+z", "editor_redo"),
        ("Super+y", "editor_redo"),
        ("Super+x", "editor_cut"),
        ("Super+c", "editor_copy"),
        ("Super+v", "editor_paste"),
        ("Super+a", "editor_select_all"),
        ("Super+Alt+ArrowUp", "editor_add_caret_above"),
        ("Super+Alt+ArrowDown", "editor_add_caret_below"),
        ("Super+Shift+BracketLeft", "editor_fold"),
        ("Super+Shift+BracketRight", "editor_unfold"),
        ("Super+Shift+0", "editor_fold_all"),
        ("Super+Shift+j", "editor_unfold_all"),
        ("Ctrl+Space", "editor_trigger_completion"),
        ("Ctrl+g", "browser_open_goto_line"),
    ] {
        let parsed = (combo)
            .parse::<KeyCombo>()
            .ok()
            .unwrap_or_else(|| panic!("invalid combo: {combo}"));
        assert_eq!(
            vmux_manifest::command::ScopedCommand::from((
                &vmux_manifest::command::KeymapView::from((&keymap, &vscode_context)),
                &parsed
            ))
            .0,
            Some(expected_id.to_string()),
            "expected {combo} to resolve to {expected_id} in files.editor.vscode"
        );
        assert_eq!(
            vmux_manifest::command::ScopedCommand::from((
                &vmux_manifest::command::KeymapView::from((&keymap, &vim_context)),
                &parsed
            ))
            .0,
            None,
            "VSCode-only shortcut {combo} must not hijack modal Vim context"
        );
        assert_eq!(
            vmux_manifest::command::ScopedCommand::from((
                &vmux_manifest::command::KeymapView::from((&keymap, &dir_context)),
                &parsed
            ))
            .0,
            None,
            "VSCode-only shortcut {combo} must not fire in directory context"
        );
    }

    for (combo, expected_id) in [
        ("F12", "editor_goto_definition"),
        ("Shift+F12", "editor_find_references"),
        ("Super+F12", "editor_goto_implementation"),
        ("F2", "editor_rename_symbol"),
        ("Super+F2", "editor_change_all_occurrences"),
        ("Shift+Alt+f", "editor_format_document"),
        ("Ctrl+Shift+r", "editor_code_action"),
    ] {
        let parsed = (combo)
            .parse::<KeyCombo>()
            .ok()
            .unwrap_or_else(|| panic!("invalid combo: {combo}"));
        assert_eq!(
            vmux_manifest::command::ScopedCommand::from((
                &vmux_manifest::command::KeymapView::from((&keymap, &vscode_context)),
                &parsed
            ))
            .0,
            Some(expected_id.to_string()),
            "expected {combo} to resolve to {expected_id} in VSCode editor context"
        );
        assert_eq!(
            vmux_manifest::command::ScopedCommand::from((
                &vmux_manifest::command::KeymapView::from((&keymap, &vim_context)),
                &parsed
            ))
            .0,
            Some(expected_id.to_string()),
            "expected {combo} to resolve to {expected_id} in Vim editor context"
        );
        assert_eq!(
            vmux_manifest::command::ScopedCommand::from((
                &vmux_manifest::command::KeymapView::from((&keymap, &dir_context)),
                &parsed
            ))
            .0,
            None,
            "LSP shortcut {combo} must not fire in directory context"
        );
        assert_eq!(
            vmux_manifest::command::ScopedCommand::from((
                &vmux_manifest::command::KeymapView::from((&keymap, &KeyContext::default())),
                &parsed,
            ))
            .0,
            None,
            "LSP shortcut {combo} must not fire outside editor"
        );
    }
}

#[test]
fn editor_shortcuts_respect_live_rebinding_overrides() {
    let mut app = editor_shortcut_app();
    let mut keymap = build_keymap(&mut app);
    let vscode_context: KeyContext = ["files", "files.editor", "files.editor.vscode"]
        .into_iter()
        .map(str::to_string)
        .collect();

    keymap
        .bindings
        .retain(|(_, binding)| binding.command != "editor_save");
    keymap.extend([(
        Source::User,
        Binding {
            shortcut: Shortcut::Direct(("Ctrl+Alt+s").parse::<KeyCombo>().ok().unwrap()),
            command: "editor_save".to_string(),
            when: When::try_from("files.editor.vscode").ok(),
            repeatable: false,
        },
    )]);

    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &vscode_context)),
            &("Super+s").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        None
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &vscode_context)),
            &("Ctrl+Alt+s").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("editor_save".to_string())
    );

    keymap
        .bindings
        .retain(|(_, binding)| binding.command != "editor_goto_definition");
    keymap.extend([(
        Source::User,
        Binding {
            shortcut: Shortcut::Direct(("Alt+d").parse::<KeyCombo>().ok().unwrap()),
            command: "editor_goto_definition".to_string(),
            when: When::try_from("files.editor").ok(),
            repeatable: false,
        },
    )]);

    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &vscode_context)),
            &("F12").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        None
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &vscode_context)),
            &("Alt+d").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("editor_goto_definition".to_string())
    );
}

#[test]
fn editor_commands_dispatch_canonical_document_and_fold_mutations() {
    let dir = vmux_test::TempDir::new("vmux-editor-shortcuts").expect("tempdir");
    let path = dir.path().join("sample.rs");
    fs::write(&path, "fn main() {\n    let x = 1;\n}\n").unwrap();

    let mut app = editor_shortcut_app();
    <EditorSettings as SettingsSection>::set_in(
        EditorSettings {
            keymap: KeymapKind::Vscode,
            ..Default::default()
        },
        app.world_mut(),
    );
    let editor = app
        .world_mut()
        .spawn((
            FileView { path: path.clone() },
            vmux_ecs::PageMetadata::default(),
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<TextBuffer>(editor).is_none() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for FileView load"
        );
        app.update();
        thread::sleep(Duration::from_millis(5));
    }
    app.world_mut()
        .get_mut::<FoldState>(editor)
        .unwrap()
        .regions
        .push(FoldRegion { start: 0, end: 2 });

    app.world_mut()
        .write_message(CommandInvocation::from((editor, "editor_add_caret_below")));
    app.update();
    assert_eq!(
        app.world().get::<Carets>(editor).unwrap().selections.len(),
        2
    );

    app.world_mut()
        .write_message(CommandInvocation::from((editor, "editor_select_all")));
    app.update();
    let carets = app.world().get::<Carets>(editor).unwrap();
    let selection = Range::from(carets.selections[0]);
    assert_eq!(selection.start, 0);
    assert!(selection.end > 0);

    app.world_mut()
        .write_message(CommandInvocation::from((editor, "editor_cut")));
    app.update();
    assert_eq!(
        app.world()
            .get::<TextBuffer>(editor)
            .unwrap()
            .rope
            .to_string(),
        ""
    );
    assert!(app.world().get::<Revision>(editor).unwrap().dirty);

    app.world_mut()
        .write_message(CommandInvocation::from((editor, "editor_undo")));
    app.update();
    assert_eq!(
        app.world()
            .get::<TextBuffer>(editor)
            .unwrap()
            .rope
            .to_string(),
        "fn main() {\n    let x = 1;\n}\n"
    );

    app.world_mut()
        .write_message(CommandInvocation::from((editor, "editor_redo")));
    app.update();
    assert_eq!(
        app.world()
            .get::<TextBuffer>(editor)
            .unwrap()
            .rope
            .to_string(),
        ""
    );

    app.world_mut()
        .write_message(CommandInvocation::from((editor, "editor_undo")));
    app.update();

    app.world_mut()
        .write_message(CommandInvocation::from((editor, "editor_fold_all")));
    app.update();
    assert!(
        app.world()
            .get::<FoldState>(editor)
            .unwrap()
            .collapsed
            .contains(&0)
    );

    app.world_mut()
        .write_message(CommandInvocation::from((editor, "editor_unfold_all")));
    app.update();
    assert!(
        app.world()
            .get::<FoldState>(editor)
            .unwrap()
            .collapsed
            .is_empty()
    );

    app.world_mut()
        .write_message(CommandInvocation::from((editor, "editor_save")));
    app.update();
    assert!(!app.world().get::<Revision>(editor).unwrap().dirty);
}
