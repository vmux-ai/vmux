use super::group::ChatMessages;
use super::presentation::ChatPresentation;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::chat::ChatItem;
use vmux_api::session::{
    AssistantBlock, ConversationEvent, Message as ConversationMessage, RemoteAgent, RemoteApproval,
    RemoteEvent, RemoteSession, RemoteStatus, SessionId,
};

use super::prompt::AttachmentPreviews;
use super::state::{ChatRuntime, ChatUiStateProjection, RepublishChatUiState};
use crate::event::{ChatSnapshot, ChatTranscriptState, PendingApproval};

pub struct ChatConversationPlugin;

impl Plugin for ChatConversationPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(all(ui, host))]
        app.add_plugins((
            crate::ui::ChatPage::plugin(),
            crate::ui::AgentOnboardingPage::plugin(),
        ));
        app.add_message::<Reported>()
            .add_message::<Submitted>()
            .add_message::<Agents>()
            .add_systems(
                Update,
                (
                    receive_agents.before(ConversationProjection),
                    fold.before(ConversationProjection),
                    project_snapshot.in_set(ConversationProjection),
                    emit_snapshot.after(ConversationProjection),
                ),
            );
    }
}

#[derive(Message)]
pub struct Reported(pub RemoteEvent);

#[derive(Message)]
pub struct Submitted;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ConversationProjection;

#[derive(Component, PartialEq)]
pub struct Conversation {
    pub session: Option<RemoteSession>,
    pub status: RemoteStatus,
    pub approval: Option<RemoteApproval>,
}

impl Default for Conversation {
    fn default() -> Self {
        Self {
            session: None,
            status: RemoteStatus::Idle,
            approval: None,
        }
    }
}

fn fold(
    mut submitted: MessageReader<Submitted>,
    mut reported: MessageReader<Reported>,
    mut runtimes: Query<(&mut Conversation, &mut Log, &mut LiveTurn), With<ChatRuntime>>,
) {
    let Ok((mut conversation, mut log, mut live)) = runtimes.single_mut() else {
        return;
    };
    for Submitted in submitted.read() {
        if conversation.session.is_some() {
            conversation.status = RemoteStatus::Streaming;
        }
    }
    for Reported(event) in reported.read() {
        match event {
            RemoteEvent::Session { session } => {
                if log
                    .session_id
                    .as_ref()
                    .is_some_and(|session_id| session_id != &session.id)
                {
                    *log = Log::default();
                    live.0.clear();
                }
                conversation.status = session.status.clone();
                conversation.approval = session.approval.clone();
                conversation.session = Some(session.as_ref().clone());
            }
            RemoteEvent::Snapshot {
                session_id,
                through_seq,
                events,
            } => {
                let matches_session = conversation
                    .session
                    .as_ref()
                    .is_none_or(|session| &session.id == session_id);
                let has_newer_projection =
                    log.session_id.as_ref() == Some(session_id) && log.through_seq > *through_seq;
                if matches_session && !has_newer_projection {
                    *log = Log {
                        session_id: Some(session_id.clone()),
                        through_seq: *through_seq,
                        events: events.clone(),
                    };
                    live.0.clear();
                }
            }
            RemoteEvent::Delta { session_id, text } => {
                let accepts_delta = log
                    .session_id
                    .as_ref()
                    .is_none_or(|current| current == session_id);
                if accepts_delta {
                    if log.session_id.is_none() {
                        log.session_id = Some(session_id.clone());
                    }
                    live.0.push_str(text);
                }
            }
            RemoteEvent::Status { status } => {
                if !matches!(status, RemoteStatus::Streaming) {
                    conversation.approval = None;
                }
                conversation.status = status.clone();
            }
            RemoteEvent::Approval { approval } => conversation.approval = approval.clone(),
        }
    }
}

#[derive(Component, Default, PartialEq)]
pub struct Log {
    pub session_id: Option<SessionId>,
    pub through_seq: u64,
    pub events: Vec<ConversationEvent>,
}

#[derive(Component, Default, PartialEq)]
pub struct LiveTurn(pub String);

#[derive(Component, Message, Clone, Default, PartialEq)]
pub struct Agents(pub Vec<RemoteAgent>);

#[derive(Component, Default)]
pub struct Snapshot(pub ChatSnapshot);

#[derive(Component, Default)]
pub(crate) struct ConversationTranscript {
    session_id: Option<SessionId>,
    state: ChatTranscriptState,
}

type ChatProjectionOutput<'w, 's> = Query<
    'w,
    's,
    (
        Ref<'static, Snapshot>,
        Ref<'static, ConversationTranscript>,
        &'static mut ChatUiStateProjection,
    ),
    With<ChatRuntime>,
>;

type ChangedChatProjection<'w, 's> = Query<
    'w,
    's,
    (
        &'static Conversation,
        &'static Log,
        &'static LiveTurn,
        &'static Agents,
        &'static AttachmentPreviews,
        &'static mut Snapshot,
        &'static mut ConversationTranscript,
    ),
    (
        With<ChatRuntime>,
        Or<(
            Changed<Conversation>,
            Changed<Log>,
            Changed<LiveTurn>,
            Changed<Agents>,
            Changed<AttachmentPreviews>,
        )>,
    ),
>;

fn emit_snapshot(
    mut refreshes: MessageReader<RepublishChatUiState>,
    mut runtimes: ChatProjectionOutput,
) {
    let refresh = refreshes.read().count() > 0;
    let Ok((snapshot, transcript, mut projection)) = runtimes.single_mut() else {
        return;
    };
    if !refresh && !snapshot.is_changed() && !transcript.is_changed() {
        return;
    }
    super::state::ChatUiStateProjectionMut(&mut projection).write(&snapshot.0);
    super::state::ChatUiStateProjectionMut(&mut projection).write(&transcript.state);
}

fn project_snapshot(mut runtimes: ChangedChatProjection) {
    let Ok((conversation, log, live, agents, previews, mut snapshot, mut transcript)) =
        runtimes.single_mut()
    else {
        return;
    };
    let Some(session) = conversation.session.as_ref() else {
        snapshot.0 = ChatSnapshot::default();
        transcript.session_id = None;
        transcript.state = ChatTranscriptState::default();
        return;
    };
    let running = matches!(conversation.status, RemoteStatus::Streaming);
    let mut items = LogOps(log).chat_items(&live.0, running);
    for item in &mut items {
        let ChatItem::User { attachments, .. } = item else {
            continue;
        };
        super::prompt::AttachmentPreviewsOps(previews).hydrate(attachments);
    }
    let total = items.len() as u32;
    let speaker = AgentsOps(agents).named(&session.name);
    let approval = conversation.approval.as_ref().map(|pending| {
        PendingApproval::new(pending.call_id.clone(), pending.name.clone(), &pending.args)
    });
    let error = match &conversation.status {
        RemoteStatus::Errored(message) => message.clone(),
        _ => String::new(),
    };
    let (agent_id, agent_icon) = match speaker {
        Some(agent) => (agent.id.clone(), agent.icon.clone()),
        None => (session.name.clone(), String::new()),
    };
    let generation = if transcript.session_id.as_ref() == Some(&session.id) {
        transcript.state.generation.max(1)
    } else {
        transcript.state.generation.wrapping_add(1).max(1)
    };
    transcript.session_id = Some(session.id.clone());
    let (active_subagents, active_tasks) =
        super::projection::ChatTurnProjection::activity_counts(&items);
    transcript.state = ChatTranscriptState {
        generation,
        items,
        loaded_start: 0,
        total,
        active_subagents,
        active_tasks,
        ..ChatTranscriptState::default()
    };
    let mut next = ChatSnapshot {
        status: RemoteStatusLabel(&conversation.status).as_str().to_string(),
        error,
        approval,
        agent_id: agent_id.clone(),
        agent_name: session.name.clone(),
        conversation_title: session.name.clone(),
        agent_icon,
        accent_color: vmux_api::avatar::AvatarSpec::agent_color(&agent_id),
        ..ChatSnapshot::default()
    };
    ChatPresentation::apply(&mut next, transcript.state.items.is_empty());
    snapshot.0 = next;
}

fn receive_agents(
    mut messages: MessageReader<Agents>,
    mut runtimes: Query<&mut Agents, With<ChatRuntime>>,
) {
    let Ok(mut agents) = runtimes.single_mut() else {
        return;
    };
    for update in messages.read() {
        if *agents != *update {
            *agents = update.clone();
        }
    }
}

struct AgentsOps<'a>(&'a Agents);

impl<'a> AgentsOps<'a> {
    fn named(&self, name: &str) -> Option<&'a RemoteAgent> {
        self.0.0.iter().find(|agent| agent.name == name)
    }
}

pub struct LogOps<'a>(pub &'a Log);

impl LogOps<'_> {
    pub fn chat_items(&self, live_turn: &str, running: bool) -> Vec<ChatItem> {
        let mut messages = Vec::with_capacity(self.0.events.len() + 1);
        let mut timestamps = Vec::with_capacity(self.0.events.len() + 1);
        for event in &self.0.events {
            messages.push(event.message.clone());
            timestamps.push(event.created_at_ms);
        }
        if !live_turn.is_empty() {
            messages.push(ConversationMessage::Assistant {
                blocks: vec![AssistantBlock::Text(live_turn.to_string())],
            });
            timestamps.push(0);
        }
        ChatMessages::new(&[], &messages, &timestamps, &[], running)
            .tail(usize::MAX)
            .items
    }
}

struct RemoteStatusLabel<'a>(&'a RemoteStatus);

impl RemoteStatusLabel<'_> {
    fn as_str(&self) -> &'static str {
        match self.0 {
            RemoteStatus::Streaming => "streaming",
            RemoteStatus::Errored(_) => "errored",
            RemoteStatus::Interrupted => "interrupted",
            RemoteStatus::Idle => "idle",
            RemoteStatus::Starting => "preparing",
            RemoteStatus::AuthenticationRequired { .. } => "authentication",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::chat::ChatBlock;

    struct Started(App);

    impl Started {
        fn open() -> Self {
            let mut app = App::new();
            app.add_plugins((
                crate::host::state::ChatUiStatePlugin,
                ChatConversationPlugin,
            ));
            app.update();
            let mut started = Self(app);
            started.insert(Conversation::with_agent("ada"));
            started.insert(Log::sample());
            started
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
            let runtime = self
                .0
                .world()
                .iter_entities()
                .find(|entity| entity.contains::<ChatRuntime>())
                .map(|entity| entity.id())
                .expect("chat runtime");
            self.0.world_mut().entity_mut(runtime).insert(component);
            self.0.update();
        }

        fn component<T: Component>(&self) -> &T {
            self.0
                .world()
                .iter_entities()
                .find_map(|entity| entity.get::<T>())
                .expect("chat runtime component")
        }

        fn report(&mut self, event: RemoteEvent) {
            self.0.world_mut().write_message(Reported(event));
            self.0.update();
        }

        fn submit(&mut self) {
            self.0.world_mut().write_message(Submitted);
            self.0.update();
        }

        fn status(&self) -> RemoteStatus {
            self.component::<Conversation>().status.clone()
        }

        fn log(&self) -> &Log {
            self.component::<Log>()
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
                session_id: None,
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

    #[test]
    fn groups_agent_activity_into_one_turn() {
        let items = LogOps(&Log::sample()).chat_items("", false);

        assert_eq!(items.len(), 2);
        assert!(matches!(items[0], ChatItem::User { .. }));
        assert!(matches!(
            &items[1],
            ChatItem::Turn(turn) if turn.blocks.len() == 3 && !turn.running
        ));
    }

    #[test]
    fn streaming_delta_extends_the_live_turn() {
        let items = LogOps(&Log::sample()).chat_items("partial", true);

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
            session_id: None,
            through_seq: 0,
            events: ConversationEvent::from_messages(
                &SessionId::from("s"),
                100,
                &[ConversationMessage::user("hello")],
            ),
        };

        let items = LogOps(&log).chat_items("partial", true);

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
        started.0.world_mut().write_message(Submitted);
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

        let mut moved = Conversation::with_agent("ada");
        let session = moved.session.as_mut().expect("a session");
        session.id = SessionId::from("elsewhere");
        started.report(RemoteEvent::Session {
            session: Box::new(session.clone()),
        });
        assert!(started.log().events.is_empty());
        assert_eq!(started.log().session_id, None);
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
}
