use super::*;
use bevy_ecs::system::RunSystemOnce;
use bevy_time::TimePlugin;
use vmux_ecs::page::PageReady;

#[derive(Resource, Default)]
struct Published(crate::state::ChatUiState);

impl Published {
    fn record(
        trigger: On<vmux_ecs::UiStateWrite<crate::state::ChatUiState>>,
        mut published: ResMut<Self>,
    ) {
        vmux_api::UiStateProjection::apply(&mut published.0, trigger.event().update.clone());
    }
}

#[test]
fn queue_only_updates_publish_without_mutating_the_current_transcript() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, vmux_session::QueuePlugin, TranscriptPlugin))
        .init_resource::<Published>()
        .add_observer(Published::record);
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("queue".into()),
            AgentId("codex".into()),
            Name::new("Queue test"),
            RunState::Streaming,
            PromptQueue::default(),
            ImportedConversation {
                source_agent: "Codex".into(),
                source_sid: "retained".into(),
                truncated: false,
                first_prompt: None,
            },
        ))
        .id();
    for event in crate::host::handoff::HandoffEventBatch::from((
        session,
        vec![vmux_api::session::Message::user("retained history")],
    ))
    .0
    {
        app.world_mut().spawn(event);
    }
    app.world_mut()
        .run_system_once(move |mut queues: vmux_session::QueuedPrompts| {
            queues.enqueue(session, "seed".into(), Vec::new(), false);
        })
        .unwrap();
    app.world_mut()
        .run_system_once(move |mut queues: vmux_session::QueuedPrompts| queues.clear(session))
        .unwrap();
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();
    let view = app
        .world_mut()
        .spawn((SessionView, PageReady, ChildOf(stack)))
        .id();
    app.update();
    app.update();
    app.update();
    assert!(app.world().get::<ChatSynced>(view).is_some());
    let entity = app.world().entity(view);
    let revision = entity
        .get_ref::<ChatTranscriptProjection>()
        .unwrap()
        .last_changed();
    let previous = app.world().resource::<Published>().0.transcript.clone();
    app.world_mut()
        .run_system_once(move |mut queues: vmux_session::QueuedPrompts| {
            queues.enqueue(session, "queued next".into(), Vec::new(), false);
        })
        .unwrap();
    app.update();
    let state = &app.world().resource::<Published>().0;
    assert!(matches!(state.snapshot.queued.as_slice(), [prompt] if prompt.text == "queued next"));
    assert_eq!(state.transcript, previous);
    assert_eq!(
        app.world()
            .entity(view)
            .get_ref::<ChatTranscriptProjection>()
            .unwrap()
            .last_changed(),
        revision
    );
    app.world_mut().entity_mut(view).insert(PendingAgentChoice {
        session_entity: session,
        question: "Choose an agent".into(),
        options: vec!["one".into()],
    });
    app.world_mut().entity_mut(stack).insert(PageMetadata {
        icon: vmux_api::PageIcon::favicon("https://example.invalid/agent.svg"),
        ..Default::default()
    });
    app.world_mut()
        .run_system_once(move |mut queues: vmux_session::QueuedPrompts| {
            queues.enqueue(session, "with context".into(), Vec::new(), false);
        })
        .unwrap();
    app.update();
    let state = &app.world().resource::<Published>().0.snapshot;
    assert!(!state.choice_question.is_empty());
    assert!(!state.agent_icon.is_empty());
    app.world_mut()
        .entity_mut(view)
        .remove::<PendingAgentChoice>();
    app.world_mut().entity_mut(stack).remove::<PageMetadata>();
    app.world_mut()
        .run_system_once(move |mut queues: vmux_session::QueuedPrompts| {
            queues.enqueue(session, "without context".into(), Vec::new(), false);
        })
        .unwrap();
    app.update();
    let state = &app.world().resource::<Published>().0.snapshot;
    assert!(state.choice_question.is_empty());
    assert!(state.choice_options.is_empty());
    assert!(state.agent_icon.is_empty());
    app.world_mut().entity_mut(session).insert((
        Profile::registry("Canonical agent", "codex"),
        AgentConversationTitle("Stored title".into()),
    ));
    app.world_mut()
        .run_system_once(move |mut queues: vmux_session::QueuedPrompts| {
            queues.enqueue(session, "with profile".into(), Vec::new(), false);
        })
        .unwrap();
    app.update();
    let state = &app.world().resource::<Published>().0.snapshot;
    assert_eq!(state.agent_name, "Canonical agent");
    assert_eq!(state.conversation_title, "Stored title");
    app.world_mut()
        .entity_mut(session)
        .remove::<(Profile, AgentConversationTitle)>();
    app.world_mut()
        .run_system_once(move |mut queues: vmux_session::QueuedPrompts| {
            queues.enqueue(session, "without profile".into(), Vec::new(), false);
        })
        .unwrap();
    app.update();
    let state = &app.world().resource::<Published>().0.snapshot;
    assert!(state.agent_name.is_empty());
    assert_eq!(state.conversation_title, "Queue test");
    app.world_mut()
        .entity_mut(session)
        .insert(AgentId("other".into()));
    app.world_mut()
        .run_system_once(move |mut queues: vmux_session::QueuedPrompts| {
            queues.enqueue(session, "with another agent".into(), Vec::new(), false);
        })
        .unwrap();
    app.update();
    assert_eq!(
        app.world().resource::<Published>().0.snapshot.agent_id,
        "other"
    );
}

#[derive(Resource, Default)]
struct Opened(Vec<vmux_api::command_bar::OpenRequest>);

impl Opened {
    fn record(
        event: On<vmux_ecs::UiEvent<vmux_api::command_bar::OpenRequest>>,
        mut opened: ResMut<Self>,
    ) {
        opened.0.push(event.payload.clone());
    }
}

#[test]
fn tool_file_placement_is_selected_by_the_host_and_keeps_explicit_destinations() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin))
        .init_resource::<Opened>()
        .add_observer(Opened::record);
    let view = app
        .world_mut()
        .spawn((
            SessionView,
            PageMetadata {
                url: Route::Session(SessionId("files".into())).url(),
                ..Default::default()
            },
        ))
        .id();
    for (width, requested, expected) in [
        (800.0, None, OpenTarget::InNewStack),
        (
            1600.0,
            None,
            OpenTarget::InPane {
                direction: PaneDirection::Right,
                target: PaneTarget::Existing,
                mode: PaneOpenMode::NewStack,
            },
        ),
        (f64::NAN, None, OpenTarget::InNewStack),
        (1600.0, Some(OpenTarget::InNewTab), OpenTarget::InNewTab),
    ] {
        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: view,
            payload: crate::event::ChatToolFileOpen {
                url: "file:///work/main.rs".into(),
                width,
                open: requested,
            },
        });
        app.world_mut().flush();
        assert_eq!(
            app.world().resource::<Opened>().0.last().unwrap().open,
            Some(expected)
        );
    }
    let count = app.world().resource::<Opened>().0.len();
    app.world_mut().get_mut::<PageMetadata>(view).unwrap().url = "vmux://start/".into();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: view,
        payload: crate::event::ChatToolFileOpen {
            url: "file:///work/main.rs".into(),
            width: 1600.0,
            open: None,
        },
    });
    app.world_mut().flush();
    assert_eq!(app.world().resource::<Opened>().0.len(), count);
}

#[test]
fn first_snapshot_binds_the_session_before_page_ready() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin))
        .init_resource::<Published>()
        .add_observer(Published::record);
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("starting".into()),
            AgentId("codex".into()),
            Name::new("New conversation"),
            RunState::Idle,
            PromptQueue::default(),
        ))
        .id();
    app.world_mut().spawn(ChildOf(session));
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();
    let view = app.world_mut().spawn((SessionView, ChildOf(stack))).id();

    app.update();

    let state = &app.world().resource::<Published>().0;
    assert_eq!(state.viewport.session, "starting");
    assert!(state.transcript_revision > 0);
    assert!(!state.snapshot.transcript_loading);
    assert!(app.world().get::<PageReady>(view).is_none());
}

#[test]
fn first_snapshot_restores_the_history_window_before_page_ready() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin))
        .init_resource::<Published>()
        .add_observer(Published::record);
    let viewport = ChatViewport {
        top: 240,
        loaded_start: 12,
        following: false,
    };
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("saved".into()),
            AgentId("codex".into()),
            Name::new("Saved conversation"),
            RunState::Idle,
            PromptQueue::default(),
            viewport,
            ImportedConversation {
                source_agent: "Codex".into(),
                source_sid: "original".into(),
                truncated: false,
                first_prompt: None,
            },
        ))
        .id();
    for event in crate::host::handoff::HandoffEventBatch::from((
        session,
        (0..40)
            .map(|index| vmux_api::session::Message::user(format!("message {index}")))
            .collect(),
    ))
    .0
    {
        app.world_mut().spawn(event);
    }
    app.world_mut().spawn(ChildOf(session));
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();
    let view = app.world_mut().spawn((SessionView, ChildOf(stack))).id();

    app.update();

    let state = &app.world().resource::<Published>().0;
    assert_eq!(state.viewport.session, "saved");
    assert_eq!(state.viewport.position, Some(viewport));
    assert_eq!(state.transcript.loaded_start, viewport.loaded_start);
    assert!(app.world().get::<PageReady>(view).is_none());
}

#[test]
fn retained_history_pages_load_without_a_runtime_stack_binding() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin))
        .add_message::<vmux_session::ConversationHistoryMoreRequest>()
        .init_resource::<Published>()
        .add_observer(Published::record);
    let mut messages = Vec::new();
    for index in 0..80 {
        messages.push(vmux_api::session::Message::user(format!("message {index}")));
        messages.push(vmux_api::session::Message::Assistant {
            blocks: vec![vmux_api::session::AssistantBlock::Text(format!(
                "response {index}"
            ))],
        });
    }
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("saved".into()),
            AgentId("codex".into()),
            Name::new("Saved conversation"),
            RunState::Idle,
            PromptQueue::default(),
            ImportedConversation {
                source_agent: "Codex".into(),
                source_sid: "original".into(),
                truncated: false,
                first_prompt: None,
            },
        ))
        .id();
    for event in crate::host::handoff::HandoffEventBatch::from((session, messages)).0 {
        app.world_mut().spawn(event);
    }
    let stack = app.world_mut().spawn_empty().id();
    let view = app
        .world_mut()
        .spawn((
            SessionView,
            PageReady,
            ChildOf(stack),
            PageMetadata {
                url: Route::Session(SessionId("saved".into())).url(),
                ..Default::default()
            },
        ))
        .id();
    app.update();
    app.update();
    assert!(
        app.world()
            .resource::<Published>()
            .0
            .transcript
            .loaded_start
            > 0
    );
    while app
        .world()
        .resource::<Published>()
        .0
        .transcript
        .loaded_start
        > 0
    {
        let before = app
            .world()
            .resource::<Published>()
            .0
            .transcript
            .loaded_start;
        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: view,
            payload: ChatHistoryMoreRequest,
        });
        app.update();
        app.update();
        let transcript = &app.world().resource::<Published>().0.transcript;
        assert!(
            transcript.loaded_start < before,
            "history must advance toward the first prompt"
        );
        assert!(!transcript.loading);
    }
    let transcript = &app.world().resource::<Published>().0.transcript;
    assert_eq!(transcript.loaded_start, 0);
    assert_eq!(transcript.total, 160);
    assert!(matches!(&transcript.items[0], ChatItem::User { text, .. } if text == "message 0"));
    assert!(!transcript.loading);
}

#[test]
fn setup_lifecycle_reaches_a_synced_page_without_messages_or_status_changes() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin))
        .init_resource::<Published>()
        .add_observer(Published::record);
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("setup-lifecycle".into()),
            AgentId("codex".into()),
            Name::new("Setup"),
            RunState::Errored,
            crate::RunError("connection failed".into()),
            PromptQueue::default(),
            vmux_session::SetupPending,
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();
    let view = app
        .world_mut()
        .spawn((SessionView, PageReady {}, ChildOf(stack)))
        .id();
    app.update();
    app.update();
    assert!(app.world().get::<ChatSynced>(view).is_some());
    assert!(app.world().resource::<Published>().0.snapshot.setup_pending);
    app.world_mut()
        .entity_mut(session)
        .remove::<vmux_session::SetupPending>();
    app.update();
    let state = &app.world().resource::<Published>().0;
    assert!(!state.snapshot.setup_pending);
    assert_eq!(state.snapshot.status, "errored");
    assert!(state.transcript.items.is_empty());
}

#[test]
fn history_loading_transitions_reach_a_synced_page_without_new_messages() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin))
        .init_resource::<Published>()
        .add_observer(Published::record);
    let session = app
        .world_mut()
        .spawn((
            Session,
            AgentId("codex".into()),
            Name::new("Resume conversation"),
            RunState::Idle,
            PromptQueue::default(),
            vmux_session::TranscriptLoading,
        ))
        .id();
    app.world_mut().spawn(ChildOf(session));
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();
    let view = app
        .world_mut()
        .spawn((SessionView, PageReady {}, ChildOf(stack)))
        .id();
    app.update();
    app.update();
    assert!(app.world().get::<ChatSynced>(view).is_some());
    for loading in [false, true, false] {
        if loading {
            app.world_mut()
                .entity_mut(session)
                .insert(vmux_session::TranscriptLoading);
        } else {
            app.world_mut()
                .entity_mut(session)
                .remove::<vmux_session::TranscriptLoading>();
        }
        app.update();
        let state = &app.world().resource::<Published>().0;
        assert_eq!(state.snapshot.transcript_loading, loading);
        assert!(state.transcript_revision > 0);
        assert!(state.transcript.items.is_empty());
    }
}

#[test]
fn viewport_is_session_scoped_and_restores_the_loaded_history_window_on_revisit() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin))
        .init_resource::<Published>()
        .add_observer(Published::record);
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("saved".into()),
            AgentId("codex".into()),
            Name::new("Saved conversation"),
            RunState::Idle,
            PromptQueue::default(),
            ImportedConversation {
                source_agent: "Codex".into(),
                source_sid: "original".into(),
                truncated: false,
                first_prompt: None,
            },
        ))
        .id();
    for event in crate::host::handoff::HandoffEventBatch::from((
        session,
        (0..40)
            .map(|index| vmux_api::session::Message::user(format!("message {index}")))
            .collect(),
    ))
    .0
    {
        app.world_mut().spawn(event);
    }
    app.world_mut().spawn(ChildOf(session));
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();
    let metadata = PageMetadata {
        url: Route::Session(SessionId("saved".into())).url(),
        ..Default::default()
    };
    let view = app
        .world_mut()
        .spawn((SessionView, PageReady, metadata.clone(), ChildOf(stack)))
        .id();
    app.update();
    app.update();
    let total = app.world().resource::<Published>().0.transcript.total;
    assert!(total > CHAT_INITIAL_ITEM_LIMIT);
    let viewport = ChatViewport {
        top: 240,
        loaded_start: 12,
        following: false,
    };
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: view,
        payload: ChatViewportChanged {
            session: "unrelated".into(),
            viewport,
        },
    });
    app.world_mut().flush();
    assert!(app.world().get::<ChatViewport>(session).is_none());
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: view,
        payload: ChatViewportChanged {
            session: "saved".into(),
            viewport,
        },
    });
    app.world_mut().flush();
    app.world_mut().entity_mut(view).despawn();
    app.world_mut()
        .spawn((SessionView, PageReady, metadata, ChildOf(stack)));
    app.update();
    app.update();
    let restored = &app.world().resource::<Published>().0;
    assert_eq!(restored.viewport.session, "saved");
    assert_eq!(restored.viewport.position, Some(viewport));
    assert_eq!(restored.transcript.loaded_start, 12);
    assert_eq!(restored.transcript.total, total);
}

#[test]
fn streaming_snapshots_wait_for_frame_interval() {
    let wait = Some(PushState::STREAM_INTERVAL - std::time::Duration::from_millis(1));
    assert!(
        !super::PushSchedule {
            streaming: true,
            urgent: false,
            elapsed: wait
        }
        .due()
    );
    assert!(
        super::PushSchedule {
            streaming: true,
            urgent: false,
            elapsed: Some(PushState::STREAM_INTERVAL)
        }
        .due()
    );
}

#[test]
fn state_changes_and_completed_turns_push_immediately() {
    let zero = Some(std::time::Duration::ZERO);
    assert!(
        super::PushSchedule {
            streaming: true,
            urgent: true,
            elapsed: zero
        }
        .due()
    );
    assert!(
        super::PushSchedule {
            streaming: false,
            urgent: false,
            elapsed: zero
        }
        .due()
    );
}

#[test]
fn snapshot_reports_grouped_imported_item_boundary() {
    let agent = AgentId("codex".into());
    let imported = ImportedConversation {
        source_agent: "Codex".into(),
        source_sid: "codex-1".into(),
        truncated: false,
        first_prompt: None,
    };
    let imported_messages = vec![
        vmux_api::session::Message::user("one"),
        vmux_api::session::Message::Assistant {
            blocks: vec![vmux_api::session::AssistantBlock::ToolUse {
                call_id: "call-1".into(),
                name: "run".into(),
                args: "{}".into(),
                parent_call_id: None,

                kind: None,
            }],
        },
        vmux_api::session::Message::ToolResult {
            call_id: "call-1".into(),
            content: "two".into(),
            is_error: false,
        },
    ];
    let queue = PromptQueue::default();
    let snapshot = ChatProjection::from(ChatProjectionInput {
        agent_id: &agent,
        messages: &[],
        message_times: &[],
        state: &RunState::Idle,
        run_approval: None,
        run_error: None,
        turn_meta: None,
        profile: None,
        user_profile: None,
        meta: None,
        queue: &queue,
        queued: Vec::new(),
        imported: Some(&imported),
        imported_messages: &imported_messages,
        conversation_title: None,
        fallback_title: "",
        transcript_loading: false,
        choice: None,
        viewport: None,
        event_ids: &[],
    })
    .snapshot;

    assert_eq!(snapshot.handoff_message_count, 2);
}

#[test]
fn snapshot_includes_approval_tool_and_input() {
    let agent = AgentId("codex".into());
    let approval = crate::RunApproval {
        call_id: "call-1".into(),
        name: "vmux.run".into(),
        args: serde_json::json!({"command": "echo hi", "focus": true}),
    };
    let queue = PromptQueue::default();
    let snapshot = ChatProjection::from(ChatProjectionInput {
        agent_id: &agent,
        messages: &[],
        message_times: &[],
        state: &RunState::AwaitingApproval,
        run_approval: Some(&approval),
        run_error: None,
        turn_meta: None,
        profile: None,
        user_profile: None,
        meta: None,
        queue: &queue,
        queued: Vec::new(),
        imported: None,
        imported_messages: &[],
        conversation_title: None,
        fallback_title: "",
        transcript_loading: false,
        choice: None,
        viewport: None,
        event_ids: &[],
    })
    .snapshot;

    let approval = snapshot.approval.expect("pending approval");
    assert_eq!(approval.name, "vmux.run");
    assert_eq!(approval.details[0].label, "Command");
    assert_eq!(approval.details[0].value, "echo hi");
    assert_eq!(approval.details[1].label, "Focus");
    assert_eq!(approval.details[1].value, "true");
}

#[test]
fn snapshot_includes_model_written_conversation_title() {
    let agent = AgentId("codex".into());
    let title = AgentConversationTitle("Refine generated chat summaries".into());
    let queue = PromptQueue::default();
    let snapshot = ChatProjection::from(ChatProjectionInput {
        agent_id: &agent,
        messages: &[],
        message_times: &[],
        state: &RunState::Idle,
        run_approval: None,
        run_error: None,
        turn_meta: None,
        profile: None,
        user_profile: None,
        meta: None,
        queue: &queue,
        queued: Vec::new(),
        imported: None,
        imported_messages: &[],
        conversation_title: Some(&title),
        fallback_title: "First prompt",
        transcript_loading: false,
        choice: None,
        viewport: None,
        event_ids: &[],
    })
    .snapshot;

    assert_eq!(
        snapshot.conversation_title,
        "Refine generated chat summaries"
    );
}

#[test]
fn snapshot_uses_session_name_until_model_writes_title() {
    let agent = AgentId("codex".into());
    let queue = PromptQueue::default();
    let snapshot = ChatProjection::from(ChatProjectionInput {
        agent_id: &agent,
        messages: &[],
        message_times: &[],
        state: &RunState::Idle,
        run_approval: None,
        run_error: None,
        turn_meta: None,
        profile: None,
        user_profile: None,
        meta: None,
        queue: &queue,
        queued: Vec::new(),
        imported: None,
        imported_messages: &[],
        conversation_title: None,
        fallback_title: "First prompt",
        transcript_loading: false,
        choice: None,
        viewport: None,
        event_ids: &[],
    })
    .snapshot;

    assert_eq!(snapshot.conversation_title, "First prompt");
}

#[test]
fn snapshot_uses_the_active_user_profile_avatar() {
    let agent = AgentId("codex".into());
    let profile = Profile::user_named("Personal".into());
    let queue = PromptQueue::default();
    let snapshot = ChatProjection::from(ChatProjectionInput {
        agent_id: &agent,
        messages: &[],
        message_times: &[],
        state: &RunState::Idle,
        run_approval: None,
        run_error: None,
        turn_meta: None,
        profile: None,
        user_profile: Some(&profile),
        meta: None,
        queue: &queue,
        queued: Vec::new(),
        imported: None,
        imported_messages: &[],
        conversation_title: None,
        fallback_title: "",
        transcript_loading: false,
        choice: None,
        viewport: None,
        event_ids: &[],
    })
    .snapshot;

    assert_eq!(snapshot.user_name, "Personal");
    assert_eq!(snapshot.user_initials, "P");
    assert_eq!(snapshot.user_color, "#3b82f6");
}

#[test]
fn page_ready_clears_chat_synced_only_for_chat_views() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin));
    let chat = app.world_mut().spawn((SessionView, ChatSynced)).id();
    let other = app.world_mut().spawn(ChatSynced).id();
    for webview in [chat, other] {
        app.world_mut()
            .trigger(vmux_ecs::UiPageReady { page: webview });
    }
    app.world_mut().flush();
    assert!(app.world().get::<ChatSynced>(chat).is_none());
    assert!(app.world().get::<ChatSynced>(other).is_some());
}

#[test]
fn route_changes_clear_chat_synced_before_reusing_a_view() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin));
    let view = app
        .world_mut()
        .spawn((
            SessionView,
            PageMetadata {
                title: "First".into(),
                url: "vmux://sessions/codex/first".into(),
                ..Default::default()
            },
        ))
        .id();
    app.update();
    app.world_mut().entity_mut(view).insert((
        ChatSynced,
        PageMetadata {
            title: "Second".into(),
            url: "vmux://sessions/codex/second".into(),
            ..Default::default()
        },
    ));

    app.update();

    assert!(app.world().get::<ChatSynced>(view).is_none());
}

#[test]
fn streaming_then_idle_records_one_duration() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin));
    let e = app.world_mut().spawn(RunState::Streaming).id();
    app.update();
    let meta = app.world().get::<AgentTurnMeta>(e).unwrap();
    assert!(meta.turn_start.is_some());
    *app.world_mut().get_mut::<RunState>(e).unwrap() = RunState::Idle;
    app.update();
    let meta = app.world().get::<AgentTurnMeta>(e).unwrap();
    assert_eq!(meta.durations.len(), 1);
    assert!(meta.turn_start.is_none());
}

#[test]
fn awaiting_approval_does_not_finalize() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin));
    let e = app.world_mut().spawn(RunState::Streaming).id();
    app.update();
    *app.world_mut().get_mut::<RunState>(e).unwrap() = RunState::AwaitingApproval;
    app.update();
    let meta = app.world().get::<AgentTurnMeta>(e).unwrap();
    assert!(meta.durations.is_empty());
    assert!(meta.turn_start.is_some());
}

#[test]
fn session_without_open_view_does_not_schedule_stream_flush_deadline() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, TranscriptPlugin));
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("background".into()),
            AgentId("codex".into()),
            Name::new("Background session"),
            RunState::Streaming,
            PromptQueue::default(),
        ))
        .id();
    app.world_mut().spawn(ChildOf(session));
    app.update();
    app.update();
    assert!(app.world().get::<PushState>(session).unwrap().pending);
    assert!(app.world().get::<Deadline<StreamFlush>>(session).is_none());
    let clock = app.world().resource::<Clock>();
    let deadline = Deadline::<StreamFlush>::after(clock, std::time::Duration::from_millis(25));
    app.world_mut().entity_mut(session).insert(deadline);
    app.update();
    assert!(app.world().get::<Deadline<StreamFlush>>(session).is_none());
}
