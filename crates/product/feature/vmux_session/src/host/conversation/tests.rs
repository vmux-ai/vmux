use super::*;
use vmux_api::chat::ChatBlock;

struct Started {
    app: App,
    session: Entity,
}

impl Started {
    fn open() -> Self {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::UiIpcPlugin,
            crate::host::state::ChatUiStatePlugin,
            ChatConversationPlugin,
        ));
        app.update();
        let session = app.world_mut().spawn(SessionId::from("s")).id();
        let mut started = Self { app, session };
        started.insert(Conversation::with_agent("ada"));
        started.insert(Log::sample());
        started
    }

    fn runtime(&self) -> Entity {
        self.app
            .world()
            .iter_entities()
            .find(|entity| entity.contains::<ChatRuntime>())
            .map(|entity| entity.id())
            .expect("chat runtime")
    }

    fn snapshot(&self) -> &ChatSnapshot {
        &self.component::<Snapshot>().0
    }

    fn transcript(&self) -> &ChatTranscriptState {
        &self.component::<ConversationTranscript>().state
    }

    fn items(&self) -> Vec<ChatItem> {
        self.transcript().items.clone()
    }

    fn insert<T: Component>(&mut self, component: T) {
        let runtime = self.runtime();
        self.app.world_mut().entity_mut(runtime).insert(component);
        self.app.update();
    }

    fn component<T: Component>(&self) -> &T {
        self.app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<T>())
            .expect("chat runtime component")
    }

    fn report(&mut self, event: RemoteEvent) {
        self.app.world_mut().write_message(Reported(event));
        self.app.update();
    }

    fn submit(&mut self) {
        self.app.world_mut().write_message(Submitted);
        self.app.update();
    }

    fn status(&self) -> RemoteStatus {
        self.component::<Conversation>().status.clone()
    }

    fn log(&self) -> &Log {
        self.component::<Log>()
    }

    fn log_session(&self) -> Option<Entity> {
        self.app
            .world()
            .get::<LogSession>(self.runtime())
            .map(|link| link.0)
    }

    fn transcript_session(&self) -> Option<Entity> {
        self.app
            .world()
            .get::<TranscriptSession>(self.runtime())
            .map(|link| link.0)
    }

    fn snapshot_of(seq: u64, text: &str) -> RemoteEvent {
        RemoteEvent::Snapshot {
            session_id: SessionId::from("s"),
            through_seq: seq,
            events: ConversationEvent::from_messages(
                &SessionId::from("s"),
                seq,
                &[ConversationMessage::user(text)],
            ),
        }
    }
}

impl Conversation {
    fn with_agent(name: &str) -> Self {
        Self {
            session: Some(RemoteSession {
                id: SessionId::from("s"),
                url: "vmux://sessions/s".to_string(),
                title: String::new(),
                name: name.to_string(),
                runtime: String::new(),
                model: None,
                cwd: String::new(),
                status: RemoteStatus::Idle,
                approval: None,
                created_at_ms: 0,
            }),
            ..Self::default()
        }
    }
}

impl<const N: usize> From<[(&str, &str); N]> for Agents {
    fn from(named: [(&str, &str); N]) -> Self {
        let mut agents = Vec::with_capacity(named.len());
        for (name, icon) in &named {
            agents.push(RemoteAgent {
                id: name.to_string(),
                name: name.to_string(),
                url: String::new(),
                icon: icon.to_string(),
            });
        }
        Self(agents)
    }
}

impl Log {
    fn sample() -> Self {
        Self {
            through_seq: 0,
            events: ConversationEvent::from_messages(
                &SessionId::from("s"),
                0,
                &[
                    ConversationMessage::user("hello"),
                    ConversationMessage::Assistant {
                        blocks: vec![AssistantBlock::Thinking("working".to_string())],
                    },
                    ConversationMessage::ToolResult {
                        call_id: "tool-1".to_string(),
                        content: "done".to_string(),
                        is_error: false,
                    },
                    ConversationMessage::Assistant {
                        blocks: vec![AssistantBlock::Text("answer".to_string())],
                    },
                ],
            ),
        }
    }
}

fn project_log_items(log: Log, live_turn: &str, running: bool) -> Vec<ChatItem> {
    let mut started = Started::open();
    let mut conversation = Conversation::with_agent("ada");
    conversation.status = if running {
        RemoteStatus::Streaming
    } else {
        RemoteStatus::Idle
    };
    started.insert(conversation);
    started.insert(log);
    started.insert(LiveTurn(live_turn.to_string()));
    started.app.update();
    started.items()
}

#[test]
fn groups_agent_activity_into_one_turn() {
    let items = project_log_items(Log::sample(), "", false);

    assert_eq!(items.len(), 2);
    assert!(matches!(items[0], ChatItem::User { .. }));
    assert!(matches!(
        &items[1],
        ChatItem::Turn(turn) if turn.blocks.len() == 3 && !turn.running
    ));
}

#[test]
fn streaming_delta_extends_the_live_turn() {
    let items = project_log_items(Log::sample(), "partial", true);

    let ChatItem::Turn(turn) = &items[1] else {
        panic!("expected a turn");
    };
    assert!(turn.running);
    assert_eq!(turn.created_at_ms, 1);
    assert_eq!(
        turn.blocks.last(),
        Some(&ChatBlock::Text("partial".to_string()))
    );
}

#[test]
fn live_turn_without_an_agent_event_has_no_timestamp() {
    let log = Log {
        through_seq: 0,
        events: ConversationEvent::from_messages(
            &SessionId::from("s"),
            100,
            &[ConversationMessage::user("hello")],
        ),
    };

    let items = project_log_items(log, "partial", true);

    assert!(matches!(
        &items[1],
        ChatItem::Turn(turn) if turn.created_at_ms == 0
    ));
}

#[test]
fn every_remote_status_names_a_state_the_shared_page_knows() {
    assert_eq!(RemoteStatusLabel(&RemoteStatus::Idle).as_str(), "idle");
    assert_eq!(
        RemoteStatusLabel(&RemoteStatus::Streaming).as_str(),
        "streaming"
    );
    assert_eq!(
        RemoteStatusLabel(&RemoteStatus::Interrupted).as_str(),
        "interrupted"
    );
    assert_eq!(
        RemoteStatusLabel(&RemoteStatus::Errored("boom".to_string())).as_str(),
        "errored"
    );
}

#[test]
fn a_token_reaches_the_page_without_waiting_for_the_log_to_catch_up() {
    let mut started = Started::open();
    started.insert(LiveTurn("partial".to_string()));

    let items = started.items();
    let Some(ChatItem::Turn(turn)) = items.last() else {
        panic!("expected the transcript to end in a turn");
    };
    assert_eq!(
        turn.blocks.last(),
        Some(&ChatBlock::Text("partial".to_string()))
    );
}

#[test]
fn leaving_a_conversation_empties_the_snapshot() {
    let mut started = Started::open();
    assert!(!started.snapshot().agent_name.is_empty());

    started.insert(Conversation::default());
    assert!(started.snapshot().agent_name.is_empty());
    assert_eq!(started.transcript().total, 0);
    assert!(started.transcript().items.is_empty());
    assert_eq!(started.transcript_session(), None);
}

#[test]
fn a_snapshot_older_than_the_log_is_refused() {
    let mut started = Started::open();
    started.report(Started::snapshot_of(7, "newer"));
    assert_eq!(started.log().through_seq, 7);

    started.report(Started::snapshot_of(3, "older"));
    assert_eq!(started.log().through_seq, 7, "the older replay is dropped");
    started.report(Started::snapshot_of(9, "newest"));
    assert_eq!(started.log().through_seq, 9);
}

#[test]
fn a_snapshot_retires_the_tokens_it_now_contains() {
    let mut started = Started::open();
    started.report(RemoteEvent::Delta {
        session_id: SessionId::from("s"),
        text: "partial".to_string(),
    });
    assert_eq!(started.component::<LiveTurn>().0, "partial");

    started.report(Started::snapshot_of(1, "folded"));
    assert!(started.component::<LiveTurn>().0.is_empty());
}

#[test]
fn submitting_runs_the_conversation_before_the_relay_says_so() {
    let mut started = Started::open();
    started.submit();

    assert!(matches!(started.status(), RemoteStatus::Streaming));
}

#[test]
fn a_reported_status_overrides_the_guess_in_the_same_turn() {
    let mut started = Started::open();
    started.app.world_mut().write_message(Submitted);
    started.report(RemoteEvent::Status {
        status: RemoteStatus::Idle,
    });

    assert!(matches!(started.status(), RemoteStatus::Idle));
}

#[test]
fn switching_sessions_drops_the_previous_log() {
    let mut started = Started::open();
    started.report(Started::snapshot_of(4, "before"));
    assert!(!started.log().events.is_empty());
    assert_eq!(started.log_session(), Some(started.session));

    let mut moved = Conversation::with_agent("ada");
    let session = moved.session.as_mut().expect("a session");
    session.id = SessionId::from("elsewhere");
    started.report(RemoteEvent::Session {
        session: Box::new(session.clone()),
    });
    assert!(started.log().events.is_empty());
    assert_eq!(started.log_session(), None);
}

#[test]
fn a_roster_that_arrives_late_still_names_the_speaker() {
    let mut started = Started::open();
    assert!(started.snapshot().agent_icon.is_empty());

    started.insert(Agents::from([("grace", "G"), ("ada", "A")]));
    assert_eq!(
        started.snapshot().agent_icon,
        "A",
        "matched by name, not order"
    );
    assert_eq!(
        started.snapshot().accent_color,
        vmux_api::avatar::AvatarSpec::agent_color("ada")
    );
}

#[test]
fn log_and_transcript_relationships_link_to_session_and_clear_on_despawn() {
    let mut started = Started::open();
    let runtime = started.runtime();
    let first_session = started.session;
    started.report(Started::snapshot_of(2, "hello"));

    assert_eq!(started.log_session(), Some(first_session));
    assert_eq!(started.transcript_session(), Some(first_session));
    assert_eq!(
        started
            .app
            .world()
            .get::<SessionConversationLogs>(first_session)
            .unwrap()
            .0,
        vec![runtime]
    );
    assert_eq!(
        started
            .app
            .world()
            .get::<SessionConversationTranscripts>(first_session)
            .unwrap()
            .0,
        vec![runtime]
    );
    let initial_generation = started.transcript().generation;
    assert_eq!(initial_generation, 1);

    started.report(Started::snapshot_of(3, "same session"));
    assert_eq!(started.transcript().generation, initial_generation);

    let second_session = started
        .app
        .world_mut()
        .spawn(SessionId::from("elsewhere"))
        .id();
    let mut moved = Conversation::with_agent("ada");
    let session = moved.session.as_mut().expect("a session");
    session.id = SessionId::from("elsewhere");
    started.report(RemoteEvent::Session {
        session: Box::new(session.clone()),
    });
    assert_eq!(started.transcript_session(), Some(second_session));
    assert_eq!(started.transcript().generation, initial_generation + 1);

    started.report(RemoteEvent::Delta {
        session_id: SessionId::from("elsewhere"),
        text: "streamed".to_string(),
    });
    assert_eq!(started.log_session(), Some(second_session));

    started.app.world_mut().despawn(second_session);
    assert_eq!(started.log_session(), None);
    assert_eq!(started.transcript_session(), None);
}
