#![cfg(feature = "git")]

use bevy_app::App;
use vmux_app::GitPlugin;
use vmux_ecs::time::TimePlugin;
use vmux_git::state::{OperationEligibility, PageControllerState, Panel};
use vmux_manifest::command::{
    Binding, CommandDefinition, CommandInvocation, CommandRuntimePlugin, KeyCombo, KeyContext,
    Keymap, Shortcut, Source, When,
};

fn git_command_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_manifest::RegistryPlugin,
        CommandRuntimePlugin,
        vmux_job::JobsPlugin,
        GitPlugin,
    ));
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
fn git_manifest_registers_scoped_shortcuts_with_zero_conflicts() {
    let mut app = git_command_app();
    let keymap = build_keymap(&mut app);

    assert!(
        Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap).is_empty(),
        "default git shortcuts must have zero conflicts: {:?}",
        Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap)
    );

    let git_context: KeyContext = ["page == git"].into_iter().map(str::to_string).collect();
    let files_context: KeyContext = ["page == git", "git.files"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let branches_context: KeyContext = ["page == git", "git.branches"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let commits_context: KeyContext = ["page == git", "git.commits"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let stash_context: KeyContext = ["page == git", "git.stash"]
        .into_iter()
        .map(str::to_string)
        .collect();

    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &git_context)),
            &("?").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("git_toggle_shortcut_help".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &git_context)),
            &("2").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("git_panel_branches".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &files_context)),
            &("Space").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("git_toggle_stage".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &files_context)),
            &("a").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("git_stage_all".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &files_context)),
            &("f").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("git_fetch".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &branches_context)),
            &("f").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("git_fast_forward_branch".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &commits_context)),
            &("Space").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("git_checkout_commit".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &stash_context)),
            &("d").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("git_stash_drop".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &KeyContext::default())),
            &("a").parse::<KeyCombo>().ok().unwrap(),
        ))
        .0,
        None
    );
}

#[test]
fn git_commands_dispatch_panel_help_and_rebound_shortcuts() {
    let mut app = git_command_app();
    let page = app
        .world_mut()
        .spawn(PageControllerState {
            focused_panel: Panel::Files,
            operations: OperationEligibility {
                stage_all: true,
                push: true,
                ..Default::default()
            },
            ..Default::default()
        })
        .id();

    app.world_mut()
        .write_message(CommandInvocation::from((page, "git_panel_branches")));
    app.world_mut()
        .write_message(CommandInvocation::from((page, "git_toggle_shortcut_help")));
    app.update();

    let controller = app.world().get::<PageControllerState>(page).unwrap();
    assert_eq!(controller.focused_panel, Panel::Branches);
    assert!(controller.shortcut_help_visible);

    app.world_mut()
        .write_message(CommandInvocation::from((page, "git_dismiss")));
    app.world_mut()
        .write_message(CommandInvocation::from((page, "git_previous_panel")));
    app.update();

    let controller = app.world().get::<PageControllerState>(page).unwrap();
    assert_eq!(controller.focused_panel, Panel::Files);
    assert!(!controller.shortcut_help_visible);

    let mut keymap = build_keymap(&mut app);
    let files_scope = When::try_from("page == git && git.files").ok();
    keymap
        .bindings
        .retain(|(_, binding)| binding.command != "git_stage_all");
    keymap.extend([(
        Source::User,
        Binding {
            shortcut: Shortcut::Direct(("z").parse::<KeyCombo>().ok().unwrap()),
            command: "git_stage_all".to_string(),
            when: files_scope,
            repeatable: false,
        },
    )]);
    let files_context: KeyContext = ["page == git", "git.files"]
        .into_iter()
        .map(str::to_string)
        .collect();
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &files_context)),
            &("a").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        None
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &files_context)),
            &("z").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("git_stage_all".to_string())
    );
}
