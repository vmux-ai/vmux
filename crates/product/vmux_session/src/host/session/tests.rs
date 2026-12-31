use super::*;
use crate::event::ChatItem;
use crate::host::transcript::{MergedTranscriptTail, TranscriptPlugin};
use crate::state::ChatUiState;
#[cfg(host)]
use bevy_ecs::system::RunSystemOnce;
use bevy_ecs::system::SystemState;
use std::path::{Path, PathBuf};
use vmux_api::command_bar::{CommandBarPage, PromptRequest};
use vmux_api::protocol::{
    AgentAttachment, AgentPayload, AgentPromptComposition, AgentRequest, AgentRequestId,
    ApprovalDecision, ClientMessage, SharedMessage,
};
use vmux_api::session::{
    AgentManagerRoute, AssistantBlock, EventId, MemberId, MemberKind, Message, SessionRouteUrl,
};
use vmux_contract::PendingPromptAttachments;
use vmux_contract::agent::{AgentRequestDispatchPlugin, AgentRequestInput, CommandOrigin};
use vmux_contract::launcher::InlineTransitionRequested;
use vmux_manifest::RegistryPlugin;
use vmux_manifest::command::{CommandBarWorkDirectory, CommandRuntimePlugin, ContributedPage};
use vmux_session::{
    ConversationAppendReceived, ConversationEvent, EventIdentity, MessageContent, RunApproval,
    RunState, SetupPending, TitlePending,
};
use vmux_test::{Driver, TestCorePlugins};

struct StartFixture(App);

impl StartFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            (TestCorePlugins, AgentRequestDispatchPlugin),
            (RegistryPlugin, CommandRuntimePlugin),
            (crate::QueuePlugin, vmux_job::JobsPlugin, ChatHostPlugin),
        ))
        .add_message::<CreateRequest>()
        .add_message::<PageOpenRequest>();
        Self(app)
    }

    fn request(&mut self, prompt: &str, stack: Entity) -> (Entity, SessionId) {
        let request = StartRequest::from((
            prompt.to_string(),
            PathBuf::new(),
            AgentId("mock".into()),
            PageOpenTarget::Stack(stack),
            Vec::new(),
        ));
        let id = request.create.id.clone();
        self.0.world_mut().write_message(request);
        self.0.update();
        let mut requests = self.0.world_mut().query::<(Entity, &PendingStart)>();
        let entity = requests
            .iter(self.0.world())
            .find(|(_, r)| r.0.create.id == id)
            .unwrap()
            .0;
        (entity, id)
    }

    fn created(&mut self, id: &SessionId) -> Entity {
        let entity = self.0.world_mut().spawn((Session, id.clone())).id();
        self.0.world_mut().trigger(Created {
            entity,
            id: id.clone(),
        });
        self.0.world_mut().flush();
        entity
    }
}

#[test]
fn accepted_starts_keep_independent_prompts_targets_and_one_completion() {
    let mut fixture = StartFixture::new();
    let first_stack = fixture.0.world_mut().spawn_empty().id();
    let second_stack = fixture.0.world_mut().spawn_empty().id();
    let (first_operation, first_id) = fixture.request("first", first_stack);
    let (second_operation, second_id) = fixture.request("second", second_stack);
    let second = fixture.created(&second_id);
    let first = fixture.created(&first_id);
    fixture.0.world_mut().trigger(Created {
        entity: first,
        id: first_id.clone(),
    });
    fixture.0.world_mut().flush();
    let requests = Driver(&mut fixture.0).drain_messages::<PageOpenRequest>();
    assert_eq!(requests.len(), 2);
    assert!(
        matches!(&requests[0].target, PageOpenTarget::Stack(target) if *target == second_stack)
    );
    assert!(matches!(&requests[1].target, PageOpenTarget::Stack(target) if *target == first_stack));
    Driver(&mut fixture.0).assert_operation(first_operation, vmux_ecs::OperationState::Succeeded);
    Driver(&mut fixture.0).assert_operation(second_operation, vmux_ecs::OperationState::Succeeded);
    let prompts = fixture
        .0
        .world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| {
            (
                queues.take_next(first).unwrap().1,
                queues.take_next(second).unwrap().1,
            )
        })
        .unwrap();
    assert_eq!(prompts, ("first".into(), "second".into()));
}

#[test]
fn a_foreign_created_fact_does_not_consume_an_accepted_start() {
    let mut fixture = StartFixture::new();
    let stack = fixture.0.world_mut().spawn_empty().id();
    let (operation, id) = fixture.request("pending", stack);
    let foreign = fixture
        .0
        .world_mut()
        .spawn((Session, SessionId("foreign".into())))
        .id();
    fixture.0.world_mut().trigger(Created {
        entity: foreign,
        id: id.clone(),
    });
    fixture.0.world_mut().flush();
    assert_eq!(
        fixture.0.world().get::<vmux_ecs::OperationState>(operation),
        Some(&vmux_ecs::OperationState::Running)
    );
    assert!(
        fixture
            .0
            .world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .next()
            .is_none()
    );
    fixture.created(&id);
    assert_eq!(
        fixture.0.world().get::<vmux_ecs::OperationState>(operation),
        Some(&vmux_ecs::OperationState::Succeeded)
    );
}

#[test]
fn a_canceled_start_cannot_enqueue_or_open_after_creation() {
    let mut fixture = StartFixture::new();
    let stack = fixture.0.world_mut().spawn_empty().id();
    let (operation, id) = fixture.request("canceled", stack);
    *fixture
        .0
        .world_mut()
        .get_mut::<vmux_ecs::OperationState>(operation)
        .unwrap() = vmux_ecs::OperationState::Canceled;
    fixture.created(&id);
    let mut prompts = fixture.0.world_mut().query::<&crate::QueuedPrompt>();
    assert_eq!(prompts.iter(fixture.0.world()).count(), 0);
    assert!(
        fixture
            .0
            .world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .next()
            .is_none()
    );
}

#[test]
fn replaying_reserved_start_request_never_duplicates_session_or_initial_prompt() {
    let mut fixture = StartFixture::new();
    let stack = fixture.0.world_mut().spawn_empty().id();
    let reserved = SessionId::new("reserved-session-1");
    let mut first_request = StartRequest::from((
        "hello world".into(),
        PathBuf::from("/tmp"),
        AgentId("codex".into()),
        PageOpenTarget::Stack(stack),
        Vec::new(),
    ));
    first_request.create.operation_id = Some(format!("session.create:{}", reserved.0));
    first_request.create.id = reserved.clone();
    fixture.0.world_mut().write_message(first_request.clone());
    fixture.0.update();
    let created = fixture.created(&reserved);
    fixture.0.update();
    assert!(
        fixture
            .0
            .world()
            .get::<vmux_session::InitialPromptSubmitted>(created)
            .is_some()
    );
    let initial_creates = fixture
        .0
        .world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .drain()
        .count();
    assert_eq!(initial_creates, 1);
    let initial_appends = fixture
        .0
        .world_mut()
        .resource_mut::<Messages<ConversationAppendReceived>>()
        .drain()
        .count();
    assert_eq!(initial_appends, 1);

    fixture.0.world_mut().write_message(first_request);
    fixture.0.update();

    let duplicate_creates = fixture
        .0
        .world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .drain()
        .count();
    assert_eq!(duplicate_creates, 0);
    let replayed_appends = fixture
        .0
        .world_mut()
        .resource_mut::<Messages<ConversationAppendReceived>>()
        .drain()
        .count();
    assert_eq!(replayed_appends, 0);
    let mut prompts = fixture.0.world_mut().query::<&crate::QueuedPrompt>();
    assert_eq!(prompts.iter(fixture.0.world()).count(), 1);
}

#[test]
fn only_the_matching_creation_rejection_marks_the_start_failed() {
    let mut fixture = StartFixture::new();
    let stack = fixture.0.world_mut().spawn_empty().id();
    let (operation, id) = fixture.request("retained", stack);
    let mut request = crate::mutation::Request::from((
        id.clone(),
        crate::mutation::Mutation {
            creation: Some(crate::mutation::Creation {
                name: "start".into(),
                description: String::new(),
                cwd: PathBuf::new(),
                agent: None,
                stage: crate::StageId("active".into()),
                created_at: 1,
                activated_at: 1,
                local: true,
            }),
            ..crate::mutation::Mutation::from(crate::mutation::MutationKind::Create)
        },
    ));
    request.operation = "accepted-create".into();
    fixture.0.world_mut().write_message(request);
    fixture.0.update();
    fixture
        .0
        .world_mut()
        .write_message(crate::mutation::Rejected {
            operation: "other-operation".into(),
            session: id.clone(),
            reason: crate::mutation::Rejection::MissingStage,
            expected: None,
            actual: None,
        });
    fixture.0.update();
    assert_eq!(
        fixture.0.world().get::<vmux_ecs::OperationState>(operation),
        Some(&vmux_ecs::OperationState::Running)
    );
    fixture
        .0
        .world_mut()
        .write_message(crate::mutation::Rejected {
            operation: "accepted-create".into(),
            session: id,
            reason: crate::mutation::Rejection::MissingStage,
            expected: None,
            actual: None,
        });
    fixture.0.update();
    assert_eq!(
        fixture.0.world().get::<vmux_ecs::OperationState>(operation),
        Some(&vmux_ecs::OperationState::Failed)
    );
    assert!(
        fixture
            .0
            .world()
            .get::<vmux_ecs::OperationError>(operation)
            .is_some()
    );
    assert_eq!(
        fixture
            .0
            .world()
            .get::<PendingStart>(operation)
            .unwrap()
            .0
            .prompt,
        "retained"
    );
}

#[test]
fn session_views_resolve_the_page_before_runtime_attachment_and_ignore_stale_targets() {
    let mut world = World::new();
    let actual = world.spawn((Session, SessionId::new("actual"))).id();
    let stale = world.spawn((Session, SessionId::new("stale"))).id();
    let stack = world.spawn(EntityTarget::<Session>::new(stale)).id();
    let view = world
        .spawn((
            SessionView,
            ChildOf(stack),
            PageMetadata {
                url: SessionRouteUrl(&Route::Session(SessionId::new("actual")), "vmux").into(),
                ..Default::default()
            },
        ))
        .id();
    let mut lookup = SystemState::<SessionViews>::new(&mut world);
    assert_eq!(lookup.get(&world).unwrap().session(view), Some(actual));
    world.entity_mut(stack).remove::<EntityTarget<Session>>();
    assert_eq!(lookup.get(&world).unwrap().session(view), Some(actual));
}

#[test]
fn a_launcher_uses_its_selected_directory_when_another_pane_is_active() {
    let mut app = App::new();
    app.add_plugins((StartPlugin, crate::QueuePlugin))
        .add_message::<CreateRequest>()
        .add_message::<PageOpenRequest>()
        .add_message::<InlineTransitionRequested>();
    let url = String::from(AgentManagerRoute {
        scheme: "vmux",
        agent: "codex",
    });
    app.world_mut().spawn(ContributedPage {
        id: "codex".into(),
        rank: 0,
        page: CommandBarPage {
            url: url.clone(),
            title: "Codex".into(),
            ..Default::default()
        },
    });
    let active = app
        .world_mut()
        .spawn(CommandBarWorkDirectory("/other-pane".into()))
        .id();
    app.world_mut().spawn(CommandBarWorkspaceSnapshot {
        stack: Some(active),
        project_root: Some("/other-project".into()),
        ..Default::default()
    });
    let stack = app
        .world_mut()
        .spawn(CommandBarWorkDirectory("/tab-default".into()))
        .id();
    let launcher = app
        .world_mut()
        .spawn((
            HostsLauncher,
            ChildOf(stack),
            CommandBarWorkDirectory("/selected-project".into()),
        ))
        .id();
    let modal = app.world_mut().spawn_empty().id();
    for (page, text) in [(launcher, "from launcher"), (modal, "from modal")] {
        app.world_mut().trigger(vmux_ecs::UiEvent {
            page,
            payload: PromptRequest {
                text: text.into(),
                target_url: Some(url.clone()),
                attachments: Vec::new(),
            },
        });
    }
    app.world_mut().flush();
    let starts: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<StartRequest>>()
        .drain()
        .collect();
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[0].create.cwd, Path::new("/selected-project"));
    assert_eq!(starts[1].create.cwd, Path::new("/other-pane"));
}

#[derive(Resource, Default)]
struct Published(ChatUiState);

#[test]
fn canonical_prepend_preserves_the_visible_items_and_generation() {
    let items = (0..512)
        .map(|index| ChatItem::User {
            event_id: format!("event-{index}"),
            text: format!("Prompt {index}"),
            context: None,
            attachments: Vec::new(),
            created_at_ms: 0,
        })
        .collect::<Vec<_>>();
    let mut projection = ChatTranscriptProjection::default();
    projection.state.generation = 7;
    projection.state.total = 512;
    projection.state.loaded_start = 0;
    projection.state.items = items.clone();
    projection.tail_start = 464;
    projection.tail = items[464..].to_vec();
    let _ = MergedTranscriptTail::from((
        &mut projection,
        TranscriptTail {
            items: items[464..].to_vec(),
            start: 976,
            total: 1024,
        },
    ));
    assert_eq!(projection.state.generation, 7);
    assert_eq!(projection.state.items, items);
    assert_eq!(projection.state.loaded_start, 512);
}

impl Published {
    fn record(trigger: On<vmux_ecs::UiStateWrite<ChatUiState>>, mut published: ResMut<Self>) {
        vmux_api::UiStateProjection::apply(&mut published.0, trigger.event().update.clone());
    }
}

#[test]
fn created_session_publishes_the_initial_prompt_before_agent_attachment() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TestCorePlugins,
        (crate::history::HistoryPlugin, crate::QueuePlugin),
        (StartPlugin, TranscriptPlugin),
        vmux_ecs::UiStatePlugin::<ChatUiState>::default(),
    ))
    .init_resource::<Published>()
    .add_message::<CreateRequest>()
    .add_message::<PageOpenRequest>()
    .add_observer(Published::record);
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut()
        .resource_mut::<Messages<StartRequest>>()
        .write(StartRequest::from((
            "Fix session startup".into(),
            PathBuf::new(),
            AgentId("mock".into()),
            PageOpenTarget::Stack(stack),
            vec![AgentAttachment {
                path: "/tmp/screenshot.png".into(),
                name: "screenshot.png".into(),
                mime_type: "image/png".into(),
                size: 42,
            }],
        )));
    app.update();
    let create = app
        .world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .drain()
        .next()
        .unwrap();
    let id = create.id.clone();
    let session = app
        .world_mut()
        .spawn((
            Session,
            id.clone(),
            AgentId("mock".into()),
            Name::new("Fix session startup"),
        ))
        .id();

    app.world_mut().trigger(Created {
        entity: session,
        id: id.clone(),
    });
    app.world_mut().spawn((SessionView, ChildOf(stack)));
    app.update();

    let mut items = app
        .world_mut()
        .query_filtered::<(&PendingPrompt, &PendingPromptAttachments), With<crate::QueuedPrompt>>();
    let (body, media) = items.single(app.world()).unwrap();
    assert_eq!(body.0, "Fix session startup");
    assert_eq!(media.0.len(), 1);
    assert_eq!(
        app.world().get::<AgentConversationTitle>(session),
        Some(&AgentConversationTitle("Fix session startup".into()))
    );
    let state = &app.world().resource::<Published>().0;
    assert_eq!(state.viewport.session, id.0);
    assert!(!state.snapshot.transcript_loading);
    assert!(state.snapshot.queued.is_empty());
    assert!(matches!(
        &state.transcript.items[0],
        ChatItem::User { text, attachments, .. }
            if text == "Fix session startup" && attachments[0].path == "/tmp/screenshot.png"
    ));
    assert!(
        app.world()
            .get::<vmux_ecs::ProcessAnchor>(session)
            .is_none()
    );
    assert!(app.world().entity(session).contains::<TitlePending>());
    let requests = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].url,
        String::from(SessionRouteUrl(&Route::Session(id), "vmux"))
    );
    assert!(matches!(requests[0].target, PageOpenTarget::Stack(target) if target == stack));
    let prompt = app
        .world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| queues.take_next(session))
        .unwrap()
        .unwrap();
    app.update();
    assert!(matches!(
        &app.world().resource::<Published>().0.transcript.items[0],
        ChatItem::User { text, .. } if text == "Fix session startup"
    ));
    let id = app.world().get::<SessionId>(session).unwrap().clone();
    app.world_mut()
        .write_message(vmux_session::SnapshotReceived {
            session: id,
            messages: vec![
                Message::from((prompt.1, prompt.2)),
                Message::Assistant {
                    blocks: vec![AssistantBlock::Text("Started".into())],
                },
            ],
        });
    app.update();
    let items = &app.world().resource::<Published>().0.transcript.items;
    assert_eq!(
        items
            .iter()
            .filter(|item| matches!(item, ChatItem::User { .. }))
            .count(),
        1
    );
    assert!(matches!(&items[1], ChatItem::Turn(turn) if turn.copy_text == "Started"));
}

struct Conversation {
    view: Entity,
    session: Entity,
}

impl Conversation {
    fn start(app: &mut App) -> Self {
        app.add_systems(Update, report_tab_identity);
        let session = app
            .world_mut()
            .spawn((
                Session,
                vmux_session::SessionId("session".into()),
                AgentId("mock".into()),
                RunState::default(),
            ))
            .id();
        let stack = app
            .world_mut()
            .spawn(vmux_ecs::EntityTarget::<Session>::new(session))
            .id();
        let view = app.world_mut().spawn((SessionView, ChildOf(stack))).id();
        Self { view, session }
    }

    fn rename(&self, app: &mut App, title: &str) {
        app.world_mut()
            .entity_mut(self.session)
            .insert(vmux_session::AgentConversationTitle(title.to_string()));
        app.update();
    }

    fn run(&self, app: &mut App, state: RunState) {
        app.world_mut().entity_mut(self.session).insert(state);
        app.update();
    }

    fn reported(&self, app: &App) -> vmux_ecs::PageIdentity {
        app.world()
            .get::<vmux_ecs::PageIdentity>(self.view)
            .cloned()
            .unwrap_or_default()
    }
}

#[test]
fn naming_a_conversation_renames_the_view_not_the_session() {
    let mut app = App::new();
    let conversation = Conversation::start(&mut app);
    conversation.rename(&mut app, "ship the relay");

    assert_eq!(
        conversation.reported(&app).title.as_deref(),
        Some("ship the relay")
    );
    assert!(
        app.world()
            .get::<vmux_ecs::PageIdentity>(conversation.session)
            .is_none()
    );
}

#[test]
fn renaming_again_replaces_the_reported_title() {
    let mut app = App::new();
    let conversation = Conversation::start(&mut app);
    conversation.rename(&mut app, "first guess");
    conversation.rename(&mut app, "what it turned out to be");

    assert_eq!(
        conversation.reported(&app).title.as_deref(),
        Some("what it turned out to be")
    );
}

#[test]
fn agent_activity_keeps_the_session_identicon_visible() {
    let mut app = App::new();
    let conversation = Conversation::start(&mut app);
    conversation.rename(&mut app, "working session");
    let favicon = conversation.reported(&app).icon;
    conversation.run(&mut app, RunState::AwaitingApproval);
    assert_eq!(conversation.reported(&app).icon, favicon);
    assert_eq!(
        favicon,
        Some(vmux_api::PageIcon::from(String::from(
            &IdenticonSpec::from("session")
        )))
    );
}

fn projection_app(mutate: bool) -> App {
    let mut app = App::new();
    app.add_plugins((AgentRequestDispatchPlugin, AgentProjectionPlugin));
    if mutate {
        app.add_plugins(crate::mutation::MutationPlugin);
    }
    app
}

#[test]
fn host_title_finalization_updates_pending_session_on_idle() {
    let mut app = projection_app(true);
    let session_id = SessionId("session".into());
    let session = app
        .world_mut()
        .spawn((
            Session,
            session_id.clone(),
            AgentSessionRoot,
            RunState::Streaming,
            TitlePending,
        ))
        .id();
    let actor_id = MemberId::from((&session_id, MemberKind::Human));
    app.world_mut().spawn((
        ConversationEvent,
        EventIdentity {
            event_id: EventId::new("e1"),
            actor_id: actor_id.clone(),
            client_op_id: None,
            sequence: 1,
            reply_to: None,
        },
        MessageContent(Message::from("Please fix the terminal resize race")),
        vmux_ecs::CreatedAt(1),
        ChildOf(session),
    ));
    app.world_mut().spawn((
        ConversationEvent,
        EventIdentity {
            event_id: EventId::new("e2"),
            actor_id,
            client_op_id: None,
            sequence: 2,
            reply_to: None,
        },
        MessageContent(Message::Assistant {
            blocks: vec![AssistantBlock::Text(
                "Fixed the terminal resize ordering in the layout system.".into(),
            )],
        }),
        vmux_ecs::CreatedAt(2),
        ChildOf(session),
    ));

    app.update();
    assert!(app.world().entity(session).contains::<TitlePending>());

    *app.world_mut().get_mut::<RunState>(session).unwrap() = RunState::Idle;
    app.update();

    assert_eq!(
        app.world().get::<AgentConversationTitle>(session),
        Some(&AgentConversationTitle(
            "Fix the terminal resize race".to_string()
        ))
    );
    assert_eq!(
        app.world().get::<Description>(session),
        Some(&Description(
            "Fixed the terminal resize ordering in the layout system.".to_string()
        ))
    );
    assert!(!app.world().entity(session).contains::<TitlePending>());
}

#[test]
fn host_title_finalization_fills_description_without_overwriting_native_title() {
    let mut app = projection_app(true);
    let session_id = SessionId("native-titled".into());
    let session = app
        .world_mut()
        .spawn((
            Session,
            session_id.clone(),
            AgentSessionRoot,
            AgentConversationTitle("Native ACP Title".to_string()),
            RunState::Streaming,
        ))
        .id();
    let actor_id = MemberId::from((&session_id, MemberKind::Human));
    app.world_mut().spawn((
        ConversationEvent,
        EventIdentity {
            event_id: EventId::new("n1"),
            actor_id: actor_id.clone(),
            client_op_id: None,
            sequence: 1,
            reply_to: None,
        },
        MessageContent(Message::from("Build a landing page")),
        vmux_ecs::CreatedAt(1),
        ChildOf(session),
    ));
    app.world_mut().spawn((
        ConversationEvent,
        EventIdentity {
            event_id: EventId::new("n2"),
            actor_id,
            client_op_id: None,
            sequence: 2,
            reply_to: None,
        },
        MessageContent(Message::Assistant {
            blocks: vec![AssistantBlock::Text(
                "Created the responsive landing page layout.".into(),
            )],
        }),
        vmux_ecs::CreatedAt(2),
        ChildOf(session),
    ));

    *app.world_mut().get_mut::<RunState>(session).unwrap() = RunState::Idle;
    app.update();

    assert_eq!(
        app.world().get::<AgentConversationTitle>(session),
        Some(&AgentConversationTitle("Native ACP Title".to_string()))
    );
    assert_eq!(
        app.world().get::<Description>(session),
        Some(&Description(
            "Created the responsive landing page layout.".to_string()
        ))
    );
}

#[test]
fn agent_choice_request_and_selection_emit_a_continuation() {
    let mut app = projection_app(false);
    let anchor = ProcessId::default();
    let session = app.world_mut().spawn((Session, AgentSessionRoot)).id();
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();
    let webview = app
        .world_mut()
        .spawn((anchor, SessionView, ChatSynced, ChildOf(stack)))
        .id();
    app.world_mut().write_message(AgentRequestInput {
        request_id: AgentRequestId::default(),
        origin: CommandOrigin::Agent {
            sid: None,
            anchor: Some(anchor),
        },
        request: AgentRequest::try_from(AgentPayload(&AgentRequestUserChoice {
            anchor,
            question: "Mode?".to_string(),
            options: vec!["Fast".to_string(), "Safe".to_string()],
        }))
        .unwrap(),
    });

    app.update();
    assert!(app.world().get::<PendingAgentChoice>(webview).is_some());
    assert!(app.world().get::<ChatSynced>(webview).is_none());

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: crate::event::ChatChoiceSelected { index: 1 },
    });
    app.world_mut().flush();

    let continuations = app
        .world_mut()
        .resource_mut::<Messages<AgentContinuationRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(continuations.len(), 1);
    assert_eq!(continuations[0].session, session);
    assert!(continuations[0].context.contains("Safe"));
    assert!(app.world().get::<PendingAgentChoice>(webview).is_none());
}

#[test]
fn setup_opens_a_session_without_creating_user_content() {
    let mut app = StartFixture::new().0;
    app.add_message::<StartRequest>();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().write_message(StartRequest {
        create: CreateRequest {
            cwd: PathBuf::new(),
            agent: Some(AgentId("mock".into())),
            ..Default::default()
        },
        target: PageOpenTarget::Stack(stack),
        setup: true,
        ..Default::default()
    });
    app.update();
    let create = app
        .world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .drain()
        .next()
        .unwrap();
    let id = create.id.clone();
    let session = app.world_mut().spawn((Session, id.clone())).id();
    app.world_mut().trigger(Created {
        entity: session,
        id: id.clone(),
    });
    app.update();
    assert!(
        app.world_mut()
            .run_system_once(move |queues: QueuedPrompts| queues.empty(session))
            .unwrap()
    );
    assert!(
        app.world_mut()
            .resource_mut::<Messages<ConversationAppendReceived>>()
            .drain()
            .next()
            .is_none()
    );
    assert!(app.world().get::<SetupPending>(session).is_some());
    assert!(app.world().get::<AgentConversationTitle>(session).is_none());
    assert!(!app.world().entity(session).contains::<TitlePending>());
    let opens: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect();
    assert_eq!(opens.len(), 1);
    assert_eq!(
        opens[0].url,
        String::from(SessionRouteUrl(&Route::Setup, "vmux"))
    );
    assert_eq!(
        Entity::from(*app.world().get::<EntityTarget<Session>>(stack).unwrap()),
        session
    );
    assert!(
        app.world()
            .get::<super::super::onboarding::SetupTarget>(stack)
            .is_some()
    );
}

#[test]
fn host_title_finalization_strips_handoff_context_envelope() {
    let mut app = projection_app(true);
    let session_id = SessionId("handoff-session".into());
    let session = app
        .world_mut()
        .spawn((
            Session,
            session_id.clone(),
            AgentSessionRoot,
            RunState::Streaming,
            TitlePending,
        ))
        .id();
    let actor_id = MemberId::from((&session_id, MemberKind::Human));
    let wrapped = String::from(AgentPromptComposition(
        "Summarize the release checklist",
        Some("VMUX CLI: Control Vmux via the vmux CLI."),
    ));
    app.world_mut().spawn((
        ConversationEvent,
        EventIdentity {
            event_id: EventId::new("h1"),
            actor_id: actor_id.clone(),
            client_op_id: None,
            sequence: 1,
            reply_to: None,
        },
        MessageContent(Message::from(wrapped)),
        vmux_ecs::CreatedAt(1),
        ChildOf(session),
    ));
    app.world_mut().spawn((
        ConversationEvent,
        EventIdentity {
            event_id: EventId::new("h2"),
            actor_id,
            client_op_id: None,
            sequence: 2,
            reply_to: None,
        },
        MessageContent(Message::Assistant {
            blocks: vec![AssistantBlock::Text(
                "Summarized the three release checklist items.".into(),
            )],
        }),
        vmux_ecs::CreatedAt(2),
        ChildOf(session),
    ));
    *app.world_mut().get_mut::<RunState>(session).unwrap() = RunState::Idle;
    app.update();
    assert_eq!(
        app.world().get::<AgentConversationTitle>(session),
        Some(&AgentConversationTitle(
            "Summarize the release checklist".to_string()
        ))
    );
}

#[test]
fn agent_session_approve_resolves_pending_approval_and_resumes_streaming() {
    let mut app = projection_app(false);
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId::new("approve-1"),
            RunState::AwaitingApproval,
            RunApproval {
                call_id: "call-42".into(),
                name: "terminal_send".into(),
                args: serde_json::json!({ "text": "cargo test" }),
            },
        ))
        .id();
    app.world_mut().write_message(AgentRequestInput {
        request_id: AgentRequestId::default(),
        origin: CommandOrigin::Agent {
            sid: None,
            anchor: None,
        },
        request: AgentRequest::try_from(AgentPayload(&AgentSessionApprove {
            sid: "approve-1".into(),
            call_id: Some("call-42".into()),
            decision: ApprovalDecision::Allow,
        }))
        .unwrap(),
    });
    app.update();
    assert_eq!(
        app.world().get::<RunState>(session),
        Some(&RunState::Streaming)
    );
    assert!(app.world().get::<RunApproval>(session).is_none());
    let service = app
        .world_mut()
        .resource_mut::<Messages<vmux_transport::ServiceRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(service.len(), 1);
    assert!(matches!(
        &service[0].0,
        ClientMessage::Shared(SharedMessage::AgentApprove {
            sid,
            call_id,
            decision: ApprovalDecision::Allow,
        }) if sid == "approve-1" && call_id == "call-42"
    ));
}
