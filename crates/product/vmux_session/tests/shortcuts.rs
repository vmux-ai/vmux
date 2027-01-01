#![cfg(feature = "app")]

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::OpenRequest;
use vmux_api::open_target::OpenTarget;
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_ecs::UiEvent;
use vmux_manifest::command::{
    Binding, CommandDefinition, CommandInvocation, CommandRuntimePlugin, KeyCombo, KeyContext,
    Keymap, Shortcut, Source, When,
};
use vmux_profile::{ActiveProfile, Paths, Profile, ProfileDirectories};
use vmux_session::event::{ManagerSelectionChanged, SessionsArchive};
use vmux_session::host::SessionManagerView;
use vmux_session::state::ManagerUiState;
use vmux_session::{RunState, Session, SessionId, SessionPlugin, Stage, StageChangedAt, StageId};
use vmux_test::{RecordedUiState, TempDir, TestCorePlugins, UiStateRecorderPlugin};

#[derive(Resource, Default)]
struct RecordedSessionShortcuts {
    opens: Vec<(String, Option<OpenTarget>)>,
    archives: Vec<(Vec<String>, bool)>,
}

fn record_open(trigger: On<UiEvent<OpenRequest>>, mut recorded: ResMut<RecordedSessionShortcuts>) {
    recorded.opens.push((
        trigger.event().payload.value.clone(),
        trigger.event().payload.open,
    ));
}

fn record_archive(
    trigger: On<UiEvent<SessionsArchive>>,
    mut recorded: ResMut<RecordedSessionShortcuts>,
) {
    recorded.archives.push((
        trigger.event().payload.ids.clone(),
        trigger.event().payload.archived,
    ));
}

fn session_command_app() -> (App, TempDir) {
    let directory = TempDir::new("vmux-session-shortcuts").unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        TestCorePlugins,
        vmux_job::JobsPlugin,
        AgentRequestDispatchPlugin,
        vmux_manifest::RegistryPlugin,
        CommandRuntimePlugin,
        SessionPlugin,
        UiStateRecorderPlugin::<ManagerUiState>::default(),
    ))
    .init_resource::<RecordedSessionShortcuts>()
    .add_observer(record_open)
    .add_observer(record_archive);
    let profile = Profile::from("session-shortcuts");
    let paths = Paths::from((profile.clone(), directory.path().to_path_buf()));
    app.world_mut().spawn((
        ActiveProfile(profile),
        Name::new("Session shortcuts profile"),
        ProfileDirectories(paths),
    ));
    app.finish();
    app.cleanup();
    app.update();
    (app, directory)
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

fn latest_manager_state(app: &App, view: Entity) -> ManagerUiState {
    let updates: Vec<_> = app
        .world()
        .iter_entities()
        .find_map(|entity| entity.get::<RecordedUiState<ManagerUiState>>())
        .expect("recorded manager state")
        .writes
        .iter()
        .filter(|(target, _)| *target == view)
        .map(|(_, update)| update.clone())
        .collect();
    if updates.is_empty() {
        ManagerUiState::default()
    } else {
        <ManagerUiState as vmux_api::UiState>::from_updates(None, updates)
    }
}

#[test]
fn session_manifest_registers_scoped_shortcuts_with_isolation_and_user_override() {
    let (mut app, _dir) = session_command_app();
    app.world_mut().spawn(CommandDefinition {
        id: "tasks_new_sample".into(),
        label: "New Task".into(),
        group: "Tasks".into(),
        shortcuts: vec![vmux_manifest::command::CommandShortcut {
            chord: false,
            key: "c".into(),
            when: Some("page == tasks && !tasks.form".into()),
            repeatable: false,
        }],
        ..Default::default()
    });
    app.world_mut().spawn(CommandDefinition {
        id: "git_stage_sample".into(),
        label: "Stage All".into(),
        group: "Git".into(),
        shortcuts: vec![vmux_manifest::command::CommandShortcut {
            chord: false,
            key: "a".into(),
            when: Some("page == git && git.files".into()),
            repeatable: false,
        }],
        ..Default::default()
    });
    let mut keymap = build_keymap(&mut app);

    assert!(
        Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap).is_empty(),
        "default session and chat shortcuts must have zero conflicts: {:?}",
        Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap)
    );

    let manager_context: KeyContext = ["page == sessions"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let chat_context: KeyContext = ["chat"].into_iter().map(str::to_string).collect();

    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &manager_context)),
            &("c").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("sessions_new".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &manager_context)),
            &("1").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("sessions_view_list".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &manager_context)),
            &("2").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("sessions_view_board".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &manager_context)),
            &("i").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("sessions_category_inbox".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &manager_context)),
            &("a").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("sessions_category_archived".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &manager_context)),
            &("e").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("sessions_archive_selected".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &manager_context)),
            &("Escape").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("sessions_clear_selection".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &manager_context)),
            &("/").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("sessions_filter".to_string())
    );

    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &chat_context)),
            &("c").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        None
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &chat_context)),
            &("Escape").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("chat_interrupt".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &KeyContext::default())),
            &("e").parse::<KeyCombo>().ok().unwrap(),
        ))
        .0,
        None
    );

    let sessions_scope = When::try_from("page == sessions").ok();
    keymap
        .bindings
        .retain(|(_, binding)| binding.command != "sessions_filter");
    keymap.extend([(
        Source::User,
        Binding {
            shortcut: Shortcut::Direct(("f").parse::<KeyCombo>().ok().unwrap()),
            command: "sessions_filter".to_string(),
            when: sessions_scope.clone(),
            repeatable: false,
        },
    )]);
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &manager_context)),
            &("/").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        None
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &manager_context)),
            &("f").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("sessions_filter".to_string())
    );

    keymap.extend([(
        Source::User,
        Binding {
            shortcut: Shortcut::Direct(("f").parse::<KeyCombo>().ok().unwrap()),
            command: "sessions_new".to_string(),
            when: sessions_scope,
            repeatable: false,
        },
    )]);
    assert!(
        !Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap).is_empty(),
        "same-scope duplicate in page == sessions must report a conflict"
    );
}

#[test]
fn sessions_manager_commands_drive_canonical_ecs_transitions() {
    let (mut app, directory) = session_command_app();
    let now = vmux_ecs::UnixMillis::now().0;
    app.world_mut().spawn((
        Session,
        SessionId("session-1".into()),
        Name::new("Investigate keymap"),
        vmux_ecs::Description::default(),
        vmux_ecs::Cwd(directory.path().to_path_buf()),
        Stage(StageId("in_progress".into())),
        vmux_ecs::CreatedAt(1),
        vmux_ecs::LastActivatedAt(now),
        StageChangedAt(now),
        RunState::Idle,
    ));
    let view = app.world_mut().spawn(SessionManagerView).id();
    app.update();

    app.world_mut()
        .write_message(CommandInvocation::from((view, "sessions_view_board")));
    app.world_mut()
        .write_message(CommandInvocation::from((view, "sessions_filter")));
    app.update();

    let state = latest_manager_state(&app, view);
    assert!(state.grid);
    assert_eq!(state.query, "#");

    app.world_mut()
        .write_message(CommandInvocation::from((view, "sessions_view_list")));
    app.world_mut().write_message(CommandInvocation::from((
        view,
        "sessions_category_archived",
    )));
    app.update();

    let state = latest_manager_state(&app, view);
    assert!(!state.grid);
    assert!(state.selected_archived);
    assert!(state.query.is_empty());

    app.world_mut()
        .write_message(CommandInvocation::from((view, "sessions_category_inbox")));
    app.update();
    let state = latest_manager_state(&app, view);
    assert!(!state.selected_archived);

    app.world_mut().trigger(UiEvent {
        page: view,
        payload: ManagerSelectionChanged {
            id: "session-1".to_string(),
            selected: true,
        },
    });
    app.update();
    assert!(
        latest_manager_state(&app, view)
            .selected_ids
            .contains("session-1")
    );

    app.world_mut()
        .write_message(CommandInvocation::from((view, "sessions_archive_selected")));
    app.world_mut()
        .write_message(CommandInvocation::from((view, "sessions_new")));
    app.update();

    let state = latest_manager_state(&app, view);
    assert!(state.selected_ids.is_empty());
    let recorded = app.world().resource::<RecordedSessionShortcuts>();
    assert_eq!(
        recorded.archives,
        vec![(vec!["session-1".to_string()], true)]
    );
    assert_eq!(
        recorded.opens,
        vec![("vmux://start/".to_string(), Some(OpenTarget::InPlace))]
    );

    app.world_mut()
        .write_message(CommandInvocation::from((view, "sessions_filter")));
    app.update();
    assert_eq!(latest_manager_state(&app, view).query, "#");

    app.world_mut()
        .write_message(CommandInvocation::from((view, "sessions_clear_selection")));
    app.update();
    assert!(latest_manager_state(&app, view).query.is_empty());
}
