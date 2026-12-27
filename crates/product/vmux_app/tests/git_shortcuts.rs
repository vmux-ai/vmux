#![cfg(feature = "git")]

use bevy_app::App;
use vmux_app::GitPlugin;
use vmux_ecs::time::TimePlugin;
use vmux_feature::command::{
    Binding, CommandDefinition, CommandInvocation, CommandRuntimePlugin, KeyCombo, KeyContext,
    Keymap, Shortcut, Source, When,
};
use vmux_git::state::{GitOperationEligibility, GitPageControllerState, GitPanel};

fn git_command_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_feature::RegistryPlugin,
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
    Keymap::defaults_with(&definitions)
}

#[test]
fn git_manifest_registers_scoped_shortcuts_with_zero_conflicts() {
    let mut app = git_command_app();
    let keymap = build_keymap(&mut app);

    assert!(
        keymap.conflicts().is_empty(),
        "default git shortcuts must have zero conflicts: {:?}",
        keymap.conflicts()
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
        keymap
            .in_context(&git_context)
            .scoped(&KeyCombo::parse("?").unwrap()),
        Some("git_toggle_shortcut_help".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&git_context)
            .scoped(&KeyCombo::parse("2").unwrap()),
        Some("git_panel_branches".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&files_context)
            .scoped(&KeyCombo::parse("Space").unwrap()),
        Some("git_toggle_stage".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&files_context)
            .scoped(&KeyCombo::parse("a").unwrap()),
        Some("git_stage_all".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&files_context)
            .scoped(&KeyCombo::parse("f").unwrap()),
        Some("git_fetch".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&branches_context)
            .scoped(&KeyCombo::parse("f").unwrap()),
        Some("git_fast_forward_branch".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&commits_context)
            .scoped(&KeyCombo::parse("Space").unwrap()),
        Some("git_checkout_commit".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&stash_context)
            .scoped(&KeyCombo::parse("d").unwrap()),
        Some("git_stash_drop".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&KeyContext::default())
            .scoped(&KeyCombo::parse("a").unwrap()),
        None
    );
}

#[test]
fn git_commands_dispatch_panel_help_and_rebound_shortcuts() {
    let mut app = git_command_app();
    let page = app
        .world_mut()
        .spawn(GitPageControllerState {
            focused_panel: GitPanel::Files,
            operations: GitOperationEligibility {
                stage_all: true,
                push: true,
                ..Default::default()
            },
            ..Default::default()
        })
        .id();

    app.world_mut()
        .write_message(CommandInvocation::new(page, "git_panel_branches"));
    app.world_mut()
        .write_message(CommandInvocation::new(page, "git_toggle_shortcut_help"));
    app.update();

    let controller = app.world().get::<GitPageControllerState>(page).unwrap();
    assert_eq!(controller.focused_panel, GitPanel::Branches);
    assert!(controller.shortcut_help_visible);

    app.world_mut()
        .write_message(CommandInvocation::new(page, "git_dismiss"));
    app.world_mut()
        .write_message(CommandInvocation::new(page, "git_previous_panel"));
    app.update();

    let controller = app.world().get::<GitPageControllerState>(page).unwrap();
    assert_eq!(controller.focused_panel, GitPanel::Files);
    assert!(!controller.shortcut_help_visible);

    let mut keymap = build_keymap(&mut app);
    let files_scope = When::parse("page == git && git.files");
    keymap
        .bindings
        .retain(|(_, binding)| binding.command != "git_stage_all");
    keymap.extend(
        Source::User,
        [Binding {
            shortcut: Shortcut::Direct(KeyCombo::parse("z").unwrap()),
            command: "git_stage_all".to_string(),
            when: files_scope,
            repeatable: false,
        }],
    );
    let files_context: KeyContext = ["page == git", "git.files"]
        .into_iter()
        .map(str::to_string)
        .collect();
    assert_eq!(
        keymap
            .in_context(&files_context)
            .scoped(&KeyCombo::parse("a").unwrap()),
        None
    );
    assert_eq!(
        keymap
            .in_context(&files_context)
            .scoped(&KeyCombo::parse("z").unwrap()),
        Some("git_stage_all".to_string())
    );
}
