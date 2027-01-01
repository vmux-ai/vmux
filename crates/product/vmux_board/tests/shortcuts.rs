#![cfg(feature = "host")]

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::PromptRequest;
use vmux_board::{
    TaskPriority, TaskStatus, TaskViewMode, TasksCreateRequest, TasksFilterCycleRequest,
    TasksPlugin, TasksRefreshRequest, TasksUiState,
};
use vmux_ecs::page::{HostsPage, PagePlugin};
use vmux_ecs::time::TimePlugin as VmuxTimePlugin;
use vmux_ecs::{UiEvent, UiPageReady};
use vmux_manifest::command::{
    Binding, CommandDefinition, CommandInvocation, CommandRuntimePlugin, KeyCombo, KeyContext,
    Keymap, Shortcut, Source, When,
};
use vmux_test::{RecordedUiState, TempDir, UiStateRecorderPlugin};

#[derive(Resource, Default)]
struct RecordedPrompts {
    prompts: Vec<String>,
    refreshes: usize,
}

fn record_prompt(trigger: On<UiEvent<PromptRequest>>, mut recorded: ResMut<RecordedPrompts>) {
    recorded.prompts.push(trigger.event().payload.text.clone());
}

fn record_refresh(
    _trigger: On<UiEvent<TasksRefreshRequest>>,
    mut recorded: ResMut<RecordedPrompts>,
) {
    recorded.refreshes += 1;
}

fn tasks_command_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        VmuxTimePlugin,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        vmux_manifest::RegistryPlugin,
        CommandRuntimePlugin,
        TasksPlugin,
        UiStateRecorderPlugin::<TasksUiState>::default(),
    ))
    .init_resource::<RecordedPrompts>()
    .add_observer(record_prompt)
    .add_observer(record_refresh);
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

fn latest_tasks_state(app: &App, page: Entity) -> TasksUiState {
    let updates: Vec<_> = app
        .world()
        .iter_entities()
        .find_map(|entity| entity.get::<RecordedUiState<TasksUiState>>())
        .expect("recorded tasks state")
        .writes
        .iter()
        .filter(|(target, _)| *target == page)
        .map(|(_, update)| update.clone())
        .collect();
    assert!(!updates.is_empty(), "recorded tasks state");
    <TasksUiState as vmux_api::UiState>::from_updates(None, updates)
}

#[test]
fn tasks_manifest_registers_scoped_shortcuts_with_isolation_and_user_override() {
    let mut app = tasks_command_app();
    app.world_mut().spawn(CommandDefinition {
        id: "git_refresh_sample".into(),
        label: "Refresh Repository".into(),
        group: "Git".into(),
        shortcuts: vec![vmux_manifest::command::CommandShortcut {
            chord: false,
            key: "r".into(),
            when: Some("page == git".into()),
            repeatable: false,
        }],
        ..Default::default()
    });
    app.world_mut().spawn(CommandDefinition {
        id: "vault_sync_sample".into(),
        label: "Sync Vault".into(),
        group: "Vault".into(),
        shortcuts: vec![vmux_manifest::command::CommandShortcut {
            chord: false,
            key: "s".into(),
            when: Some("page == vault".into()),
            repeatable: false,
        }],
        ..Default::default()
    });
    let mut keymap = build_keymap(&mut app);

    assert!(
        Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap).is_empty(),
        "default tasks shortcuts must have zero conflicts across scopes: {:?}",
        Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap)
    );

    let board_context: KeyContext = ["page == tasks"].into_iter().map(str::to_string).collect();
    let form_context: KeyContext = ["page == tasks", "tasks.form"]
        .into_iter()
        .map(str::to_string)
        .collect();

    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("c").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_new".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("s").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_cycle_status".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("p").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_cycle_priority".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("Enter").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_launch_session".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("1").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_view_kanban".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("2").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_view_list".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("3").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_view_cycle".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("ArrowDown").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_select_next".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("ArrowUp").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_select_previous".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("r").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_refresh".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("Escape").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        None
    );

    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &form_context)),
            &("c").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        None
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &form_context)),
            &("Escape").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_form_close".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &KeyContext::default())),
            &("c").parse::<KeyCombo>().ok().unwrap(),
        ))
        .0,
        None
    );

    let board_scope = When::try_from("page == tasks && !tasks.form").ok();
    keymap
        .bindings
        .retain(|(_, binding)| binding.command != "tasks_new");
    keymap.extend([(
        Source::User,
        Binding {
            shortcut: Shortcut::Direct(("n").parse::<KeyCombo>().ok().unwrap()),
            command: "tasks_new".to_string(),
            when: board_scope.clone(),
            repeatable: false,
        },
    )]);
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("c").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        None
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &board_context)),
            &("n").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("tasks_new".to_string())
    );

    keymap.extend([(
        Source::User,
        Binding {
            shortcut: Shortcut::Direct(("n").parse::<KeyCombo>().ok().unwrap()),
            command: "tasks_refresh".to_string(),
            when: board_scope,
            repeatable: false,
        },
    )]);
    assert!(
        !Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap).is_empty(),
        "same-scope duplicate in page == tasks && !tasks.form must report a conflict"
    );
}

#[test]
fn tasks_commands_drive_canonical_board_state_transitions() {
    let dir = TempDir::new("vmux-tasks-shortcuts").unwrap();
    let mut app = tasks_command_app();
    let page = app
        .world_mut()
        .spawn((
            HostsPage,
            vmux_ecs::PageMetadata {
                url: "vmux://tasks/".to_string(),
                ..Default::default()
            },
        ))
        .id();
    app.world_mut().trigger(UiPageReady { page });
    app.update();

    app.world_mut().trigger(UiEvent {
        page,
        payload: TasksRefreshRequest {
            root: Some(dir.path().to_string_lossy().into_owned()),
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: TasksCreateRequest {
            title: "First sprint task".to_string(),
            priority: TaskPriority::Medium,
            cycle: "Sprint 1".to_string(),
            description: String::new(),
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: TasksCreateRequest {
            title: "Second sprint task".to_string(),
            priority: TaskPriority::Low,
            cycle: "Sprint 1".to_string(),
            description: String::new(),
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: TasksCreateRequest {
            title: "Other cycle task".to_string(),
            priority: TaskPriority::Low,
            cycle: "Sprint 2".to_string(),
            description: String::new(),
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: TasksFilterCycleRequest {
            cycle: Some("Sprint 1".to_string()),
        },
    });
    app.update();

    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_view_list")));
    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_select_next")));
    app.update();

    let state = latest_tasks_state(&app, page);
    assert_eq!(state.view_mode, TaskViewMode::List);
    assert_eq!(state.selected_id.as_deref(), Some("TSK-2"));

    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_select_previous")));
    app.update();
    let state = latest_tasks_state(&app, page);
    assert_eq!(state.selected_id.as_deref(), Some("TSK-1"));

    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_cycle_status")));
    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_cycle_priority")));
    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_view_cycle")));
    app.update();

    let state = latest_tasks_state(&app, page);
    assert_eq!(state.view_mode, TaskViewMode::Cycle);
    let first = state.tasks.iter().find(|task| task.id == "TSK-1").unwrap();
    assert_eq!(first.status, TaskStatus::InProgress);
    assert_eq!(first.priority, TaskPriority::High);

    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_new")));
    app.update();
    let state = latest_tasks_state(&app, page);
    assert!(state.form.open);

    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_view_kanban")));
    app.update();
    let state = latest_tasks_state(&app, page);
    assert_eq!(state.view_mode, TaskViewMode::Cycle);

    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_form_close")));
    app.update();
    let state = latest_tasks_state(&app, page);
    assert!(!state.form.open);

    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_view_kanban")));
    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_launch_session")));
    app.world_mut()
        .write_message(CommandInvocation::from((page, "tasks_refresh")));
    app.update();

    let state = latest_tasks_state(&app, page);
    assert_eq!(state.view_mode, TaskViewMode::Kanban);
    let recorded = app.world().resource::<RecordedPrompts>();
    assert_eq!(recorded.prompts.len(), 1);
    assert!(recorded.prompts[0].contains("TSK-1"));
    assert_eq!(recorded.refreshes, 2);
}
