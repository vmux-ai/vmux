use super::TranscriptPage;
use super::group::{ChatMessages, ChatPageTail};
use super::presentation::ChatPresentation;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_api::avatar::AvatarSpec;
use vmux_api::chat::ChatItem;
use vmux_api::session::{
    AssistantBlock, Message as ConversationMessage, RemoteEvent, RemoteStatus, SessionId,
};
pub use vmux_contract::session::remote::{
    Agents, Conversation, LiveTurn, Log, LogSession, Reported, SessionConversationLogs, Snapshot,
    Submitted,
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
                    (project_transcript, ApplyDeferred, project_snapshot)
                        .chain()
                        .in_set(ConversationProjection),
                    emit_snapshot.after(ConversationProjection),
                ),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ConversationProjection;

fn fold(
    mut submitted: MessageReader<Submitted>,
    mut reported: MessageReader<Reported>,
    If(runtime): If<
        Single<
            (
                Entity,
                &mut Conversation,
                &mut Log,
                Option<&LogSession>,
                &mut LiveTurn,
            ),
            With<ChatRuntime>,
        >,
    >,
    sessions: Query<(Entity, &SessionId), Without<vmux_ecs::OperationState>>,
    mut commands: Commands,
) {
    let (runtime, mut conversation, mut log, log_session, mut live) = runtime.into_inner();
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
                    .and_then(|entity| sessions.get(entity).ok().map(|(_, id)| id))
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
                let has_newer_projection = current_log_session
                    .and_then(|entity| sessions.get(entity).ok().map(|(_, id)| id))
                    == Some(target_id)
                    && log.through_seq > *through_seq;
                if matches_session && !has_newer_projection {
                    *log = Log {
                        through_seq: *through_seq,
                        events: events.clone(),
                    };
                    current_log_session = if current_log_session.is_some_and(|entity| {
                        sessions.get(entity).ok().map(|(_, id)| id) == Some(target_id)
                    }) {
                        current_log_session
                    } else {
                        sessions
                            .iter()
                            .find(|(_, id)| *id == target_id)
                            .map(|(entity, _)| entity)
                    };
                    live.0.clear();
                }
            }
            RemoteEvent::Delta {
                session_id: target_id,
                text,
            } => {
                let accepts_delta = current_log_session
                    .and_then(|entity| sessions.get(entity).ok().map(|(_, id)| id))
                    .is_none_or(|current| current == target_id);
                if accepts_delta {
                    if current_log_session.is_none() {
                        current_log_session = sessions
                            .iter()
                            .find(|(_, id)| *id == target_id)
                            .map(|(entity, _)| entity);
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
                commands.entity(runtime).insert(LogSession(session));
            }
            None => {
                commands.entity(runtime).remove::<LogSession>();
            }
        }
    }
}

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

fn emit_snapshot(
    mut refreshes: MessageReader<RepublishChatUiState>,
    mut runtimes: Query<
        (
            Ref<'static, Snapshot>,
            Ref<'static, ConversationTranscript>,
            &mut ChatUiStateProjection,
        ),
        With<ChatRuntime>,
    >,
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
    If(runtime): If<
        Single<
            (
                Entity,
                &Conversation,
                &Log,
                &LiveTurn,
                &AttachmentPreviews,
                &mut ConversationTranscript,
                Option<&TranscriptSession>,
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
        >,
    >,
    sessions: Query<(Entity, &SessionId), Without<vmux_ecs::OperationState>>,
    mut commands: Commands,
) {
    let (runtime, conversation, log, live, previews, mut transcript, transcript_session) =
        runtime.into_inner();
    let Some(session) = conversation.session.as_ref() else {
        transcript.state = ChatTranscriptState::default();
        if transcript_session.is_some() {
            commands.entity(runtime).remove::<TranscriptSession>();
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
    let grouped = ChatMessages {
        live: &messages,
        message_times: &timestamps,
        running,
        ..ChatMessages::default()
    };
    let mut items = TranscriptPage::from(ChatPageTail {
        messages: &grouped,
        limit: usize::MAX,
    })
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
    let target_session = if current_transcript
        .is_some_and(|entity| sessions.get(entity).ok().map(|(_, id)| id) == Some(&session.id))
    {
        current_transcript
    } else {
        sessions
            .iter()
            .find(|(_, id)| *id == &session.id)
            .map(|(entity, _)| entity)
    };
    let generation = if target_session.is_some() && current_transcript == target_session {
        transcript.state.generation.max(1)
    } else {
        transcript.state.generation.wrapping_add(1).max(1)
    };
    if target_session != current_transcript {
        match target_session {
            Some(entity) => {
                commands.entity(runtime).insert(TranscriptSession(entity));
            }
            None => {
                commands.entity(runtime).remove::<TranscriptSession>();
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

fn project_snapshot(
    If(runtime): If<
        Single<
            (
                &Conversation,
                &Agents,
                &ConversationTranscript,
                &mut Snapshot,
            ),
            (
                With<ChatRuntime>,
                Or<(
                    Changed<Conversation>,
                    Changed<Agents>,
                    Changed<ConversationTranscript>,
                )>,
            ),
        >,
    >,
) {
    let (conversation, agents, transcript, mut snapshot) = runtime.into_inner();
    let Some(session) = conversation.session.as_ref() else {
        snapshot.0 = ChatSnapshot::default();
        return;
    };
    let speaker = agents.0.iter().find(|agent| agent.name == session.name);
    let approval = conversation.approval.as_ref().map(|pending| {
        PendingApproval::from((pending.call_id.clone(), pending.name.clone(), &pending.args))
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
        status: RemoteStatusLabel(&conversation.status).as_ref().to_string(),
        error,
        approval,
        agent_id: agent_id.clone(),
        agent_name: session.name.clone(),
        conversation_title: session.name.clone(),
        agent_icon,
        accent_color: AvatarSpec::from(("", agent_id.as_str())).color,
        ..ChatSnapshot::default()
    };
    let () = ChatPresentation {
        snapshot: &mut next,
        transcript_empty: transcript.state.items.is_empty(),
    }
    .into();
    snapshot.0 = next;
}

fn receive_agents(
    mut messages: PopulatedMessageReader<Agents>,
    If(mut agents): If<Single<&mut Agents, With<ChatRuntime>>>,
) {
    for update in messages.read() {
        if **agents != *update {
            **agents = update.clone();
        }
    }
}

struct RemoteStatusLabel<'a>(&'a RemoteStatus);

impl RemoteStatusLabel<'_> {
    #[cfg(test)]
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

impl AsRef<str> for RemoteStatusLabel<'_> {
    fn as_ref(&self) -> &str {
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
