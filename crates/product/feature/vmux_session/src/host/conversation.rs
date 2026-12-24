use super::group::ChatMessages;
use super::presentation::ChatPresentation;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::chat::ChatItem;
use vmux_api::session::{
    AssistantBlock, ConversationEvent, Message as ConversationMessage, RemoteAgent, RemoteApproval,
    RemoteEvent, RemoteSession, RemoteStatus, SessionId,
};

use super::prompt::AttachmentPreviews;
use super::state::{ChatRuntime, ChatUiStateProjection, RepublishChatUiState};
use crate::event::{ChatSnapshot, ChatTranscriptState, PendingApproval};

#[cfg(test)]
mod tests;

pub struct ChatConversationPlugin;

impl Plugin for ChatConversationPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(all(ui, host, feature = "ui"))]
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
                    (project_transcript, project_snapshot)
                        .chain()
                        .in_set(ConversationProjection),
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

#[derive(SystemParam)]
struct ConversationSessions<'w, 's> {
    sessions: Query<'w, 's, (Entity, &'static SessionId), Without<vmux_ecs::OperationState>>,
    commands: Commands<'w, 's>,
}

impl ConversationSessions<'_, '_> {
    fn id(&self, entity: Entity) -> Option<&SessionId> {
        self.sessions.get(entity).ok().map(|(_, id)| id)
    }

    fn resolve(&self, current: Option<Entity>, target: &SessionId) -> Option<Entity> {
        if current.is_some_and(|entity| self.id(entity) == Some(target)) {
            return current;
        }
        self.sessions
            .iter()
            .find(|(_, id)| *id == target)
            .map(|(entity, _)| entity)
    }
}

fn fold(
    mut submitted: MessageReader<Submitted>,
    mut reported: MessageReader<Reported>,
    mut runtimes: Query<
        (
            Entity,
            &mut Conversation,
            &mut Log,
            Option<&LogSession>,
            &mut LiveTurn,
        ),
        With<ChatRuntime>,
    >,
    mut sessions: ConversationSessions,
) {
    let Ok((runtime, mut conversation, mut log, log_session, mut live)) = runtimes.single_mut()
    else {
        return;
    };
    let initial_log_session = log_session.map(|link| link.0);
    let mut current_log_session = initial_log_session;
    for Submitted in submitted.read() {
        if conversation.session.is_some() {
            conversation.status = RemoteStatus::Streaming;
        }
    }
    for Reported(event) in reported.read() {
        match event {
            RemoteEvent::Session { session } => {
                if current_log_session
                    .and_then(|entity| sessions.id(entity))
                    .is_some_and(|session_id| session_id != &session.id)
                {
                    *log = Log::default();
                    current_log_session = None;
                    live.0.clear();
                }
                conversation.status = session.status.clone();
                conversation.approval = session.approval.clone();
                conversation.session = Some(session.as_ref().clone());
            }
            RemoteEvent::Snapshot {
                session_id: target_id,
                through_seq,
                events,
            } => {
                let matches_session = conversation
                    .session
                    .as_ref()
                    .is_none_or(|session| &session.id == target_id);
                let has_newer_projection =
                    current_log_session.and_then(|entity| sessions.id(entity)) == Some(target_id)
                        && log.through_seq > *through_seq;
                if matches_session && !has_newer_projection {
                    *log = Log {
                        through_seq: *through_seq,
                        events: events.clone(),
                    };
                    current_log_session = sessions.resolve(current_log_session, target_id);
                    live.0.clear();
                }
            }
            RemoteEvent::Delta {
                session_id: target_id,
                text,
            } => {
                let accepts_delta = current_log_session
                    .and_then(|entity| sessions.id(entity))
                    .is_none_or(|current| current == target_id);
                if accepts_delta {
                    if current_log_session.is_none() {
                        current_log_session = sessions.resolve(None, target_id);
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
    if current_log_session != initial_log_session {
        match current_log_session {
            Some(session) => {
                sessions
                    .commands
                    .entity(runtime)
                    .insert(LogSession(session));
            }
            None => {
                sessions.commands.entity(runtime).remove::<LogSession>();
            }
        }
    }
}

#[derive(Component, Default, PartialEq)]
pub struct Log {
    pub through_seq: u64,
    pub events: Vec<ConversationEvent>,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[relationship(relationship_target = SessionConversationLogs)]
pub struct LogSession(pub Entity);

#[derive(Component)]
#[relationship_target(relationship = LogSession)]
pub struct SessionConversationLogs(Vec<Entity>);

#[derive(Component, Default, PartialEq)]
pub struct LiveTurn(pub String);

#[derive(Component, Message, Clone, Default, PartialEq)]
pub struct Agents(pub Vec<RemoteAgent>);

#[derive(Component, Default)]
pub struct Snapshot(pub ChatSnapshot);

#[derive(Component, Default)]
pub(crate) struct ConversationTranscript {
    state: ChatTranscriptState,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[relationship(relationship_target = SessionConversationTranscripts)]
pub(crate) struct TranscriptSession(pub(crate) Entity);

#[derive(Component)]
#[relationship_target(relationship = TranscriptSession)]
pub(crate) struct SessionConversationTranscripts(Vec<Entity>);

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

type ChangedTranscriptProjection<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Conversation,
        &'static Log,
        &'static LiveTurn,
        &'static AttachmentPreviews,
        &'static mut ConversationTranscript,
        Option<&'static TranscriptSession>,
    ),
    (
        With<ChatRuntime>,
        Or<(
            Changed<Conversation>,
            Changed<Log>,
            Changed<LiveTurn>,
            Changed<AttachmentPreviews>,
        )>,
    ),
>;

type ChangedSnapshotProjection<'w, 's> = Query<
    'w,
    's,
    (
        &'static Conversation,
        &'static Agents,
        &'static ConversationTranscript,
        &'static mut Snapshot,
    ),
    (
        With<ChatRuntime>,
        Or<(
            Changed<Conversation>,
            Changed<Agents>,
            Changed<ConversationTranscript>,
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
    projection.patches.push(snapshot.0.clone().into());
    projection.patches.push(transcript.state.clone().into());
}

fn project_transcript(
    mut runtimes: ChangedTranscriptProjection,
    mut sessions: ConversationSessions,
) {
    let Ok((runtime, conversation, log, live, previews, mut transcript, transcript_session)) =
        runtimes.single_mut()
    else {
        return;
    };
    let Some(session) = conversation.session.as_ref() else {
        transcript.state = ChatTranscriptState::default();
        if transcript_session.is_some() {
            sessions
                .commands
                .entity(runtime)
                .remove::<TranscriptSession>();
        }
        return;
    };
    let running = matches!(conversation.status, RemoteStatus::Streaming);
    let mut messages = Vec::with_capacity(log.events.len() + 1);
    let mut timestamps = Vec::with_capacity(log.events.len() + 1);
    for event in &log.events {
        messages.push(event.message.clone());
        timestamps.push(event.created_at_ms);
    }
    if !live.0.is_empty() {
        messages.push(ConversationMessage::Assistant {
            blocks: vec![AssistantBlock::Text(live.0.clone())],
        });
        timestamps.push(0);
    }
    let mut items = ChatMessages::new(&[], &messages, &timestamps, &[], running)
        .tail(usize::MAX)
        .items;
    for item in &mut items {
        let ChatItem::User { attachments, .. } = item else {
            continue;
        };
        for attachment in attachments {
            if !attachment.preview_data_url.is_empty() {
                continue;
            }
            let Some(preview) = previews.0.get(&attachment.path) else {
                continue;
            };
            if preview.preview_data_url.is_empty() {
                continue;
            }
            attachment
                .preview_data_url
                .clone_from(&preview.preview_data_url);
        }
    }
    let total = items.len() as u32;
    let current_transcript = transcript_session.map(|link| link.0);
    let target_session = sessions.resolve(current_transcript, &session.id);
    let generation = if target_session.is_some() && current_transcript == target_session {
        transcript.state.generation.max(1)
    } else {
        transcript.state.generation.wrapping_add(1).max(1)
    };
    if target_session != current_transcript {
        match target_session {
            Some(entity) => {
                sessions
                    .commands
                    .entity(runtime)
                    .insert(TranscriptSession(entity));
            }
            None => {
                sessions
                    .commands
                    .entity(runtime)
                    .remove::<TranscriptSession>();
            }
        }
    }
    let (active_subagents, active_tasks) =
        <(u32, u32)>::from(super::projection::ChatActivityCounts(&items));
    transcript.state = ChatTranscriptState {
        generation,
        items,
        loaded_start: 0,
        total,
        active_subagents,
        active_tasks,
        ..ChatTranscriptState::default()
    };
}

fn project_snapshot(mut runtimes: ChangedSnapshotProjection) {
    let Ok((conversation, agents, transcript, mut snapshot)) = runtimes.single_mut() else {
        return;
    };
    let Some(session) = conversation.session.as_ref() else {
        snapshot.0 = ChatSnapshot::default();
        return;
    };
    let speaker = agents.0.iter().find(|agent| agent.name == session.name);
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
