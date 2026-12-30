use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{
    AgentRunStatus, ClientMessage, ServiceMessage, SharedEvent, SharedMessage,
};
use vmux_transport::{ServiceInbound, ServiceMessageIngressSet, ServiceRequest};

use super::contract::{
    ConfigOption, PendingApproval, RecentSessionEntry, RunStatusKind, StartPhase, TranscriptEntry,
    TranscriptKind,
};
use super::protocol::{SetAcpConfigRequest, SpawnAcpRequest};
use super::state::StartSession;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct StartIngestSet;

pub(super) struct StartIngestPlugin;

impl Plugin for StartIngestPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (session, service)
                .chain()
                .in_set(StartIngestSet)
                .after(ServiceMessageIngressSet),
        );
    }
}

struct SharedEventIngest<'a> {
    event: &'a SharedEvent,
    session: &'a mut StartSession,
}

impl From<SharedEventIngest<'_>> for () {
    fn from(SharedEventIngest { event, session }: SharedEventIngest<'_>) {
        match event {
            SharedEvent::AgentDelta { sid, text } => {
                if session.active_session_id.as_deref() != Some(sid.as_str()) {
                    return;
                }
                session.phase = StartPhase::Active;
                session.run_status = RunStatusKind::Streaming;
                session.streaming_delta.push_str(text);
                session.dirty = true;
            }
            SharedEvent::AgentRunStatusChanged { sid, status } => {
                if session.active_session_id.as_deref() != Some(sid.as_str()) {
                    return;
                }
                session.phase = StartPhase::Active;
                session.run_status = match status {
                    AgentRunStatus::Idle
                    | AgentRunStatus::Starting
                    | AgentRunStatus::AuthenticationRequired { .. } => RunStatusKind::Idle,
                    AgentRunStatus::Streaming => RunStatusKind::Streaming,
                    AgentRunStatus::Interrupted => RunStatusKind::Interrupted,
                    AgentRunStatus::Errored(message) => {
                        session.error_message = Some(message.clone());
                        RunStatusKind::Errored
                    }
                };
                if session.run_status != RunStatusKind::Streaming
                    && !session.streaming_delta.is_empty()
                {
                    let finished = mem::take(&mut session.streaming_delta);
                    session.messages.push(TranscriptEntry {
                        kind: TranscriptKind::Assistant,
                        title: String::new(),
                        body: finished,
                        is_error: false,
                    });
                }
                session.dirty = true;
            }
            SharedEvent::AgentAwaitingApproval {
                sid,
                call_id,
                name,
                args,
            } => {
                if session.active_session_id.as_deref() != Some(sid.as_str()) {
                    return;
                }
                session.pending_approval = Some(PendingApproval::from((
                    call_id.as_str(),
                    name.as_str(),
                    args,
                )));
                session.dirty = true;
            }
            SharedEvent::AgentApprovalResolved { sid, call_id } => {
                if session.active_session_id.as_deref() != Some(sid.as_str()) {
                    return;
                }
                if session
                    .pending_approval
                    .as_ref()
                    .is_some_and(|pending| pending.call_id == *call_id)
                {
                    session.pending_approval = None;
                    session.dirty = true;
                }
            }
            SharedEvent::AgentMessagesSnapshot { sid, messages } => {
                if session.active_session_id.as_deref() != Some(sid.as_str()) {
                    return;
                }
                session.phase = StartPhase::Active;
                session.messages.clear();
                for msg in messages {
                    match TranscriptEntry::try_from(msg) {
                        Ok(entry) => session.messages.push(entry),
                        Err(blocks) => {
                            session
                                .messages
                                .extend(blocks.iter().map(TranscriptEntry::from));
                        }
                    }
                }
                session.streaming_delta.clear();
                session.dirty = true;
            }
            SharedEvent::AcpAgentInfo { sid, name }
                if session.active_session_id.as_deref() == Some(sid.as_str())
                    && session.session_title.is_empty() =>
            {
                session.session_title = name.clone();
                session.dirty = true;
            }
            _ => {}
        }
    }
}

fn session(
    mut inbound: MessageReader<ServiceInbound>,
    mut sessions: Query<&mut StartSession>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    for message in inbound.read() {
        for mut session in &mut sessions {
            match &message.0 {
                ServiceMessage::AcpSessionCatalog {
                    agent_id, sessions, ..
                } if *agent_id == session.selected_agent_id => {
                    session.recent_sessions = sessions
                        .iter()
                        .take(12)
                        .map(|entry| RecentSessionEntry {
                            id: entry.id.clone(),
                            title: if entry.title.trim().is_empty() {
                                entry.id.clone()
                            } else {
                                entry.title.clone()
                            },
                            cwd: entry.cwd.clone(),
                            updated_at: entry.updated_at.clone(),
                            agent_id: agent_id.clone(),
                        })
                        .collect();
                    if session.resume_latest && session.active_session_id.is_none() {
                        session.resume_latest = false;
                        let latest = session.recent_sessions.first().map(|item| item.id.clone());
                        if let Some(req) = SpawnAcpRequest::from((&mut *session, latest)).0 {
                            requests.write(req);
                        }
                    }
                    session.dirty = true;
                }
                ServiceMessage::AcpSessionCreated {
                    sid,
                    acp_session_id,
                } if session.active_session_id.as_deref() == Some(sid.as_str()) => {
                    session.active_acp_session_id = Some(acp_session_id.clone());
                    session.phase = StartPhase::Active;
                    let queued = mem::take(&mut session.pending_prompts);
                    for prompt in queued {
                        session.run_status = RunStatusKind::Streaming;
                        let preferred_mode = (!session.selected_mode.is_empty())
                            .then(|| session.selected_mode.clone());
                        requests.write(ServiceRequest(ClientMessage::Shared(
                            SharedMessage::AgentInput {
                                sid: sid.clone(),
                                text: prompt,
                                context: None,
                                attachments: Vec::new(),
                                preferred_mode,
                            },
                        )));
                    }
                    session.dirty = true;
                }
                _ => {}
            }
        }
    }
}

fn service(
    mut inbound: MessageReader<ServiceInbound>,
    mut sessions: Query<&mut StartSession>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    for message in inbound.read() {
        for mut session in &mut sessions {
            match &message.0 {
                ServiceMessage::AcpSessionTitleUpdated { sid, title }
                    if session.active_session_id.as_deref() == Some(sid.as_str()) =>
                {
                    session.session_title = title.clone();
                    session.dirty = true;
                }
                ServiceMessage::AcpSessionConfigState { sid, configs }
                    if session.active_session_id.as_deref() == Some(sid.as_str()) =>
                {
                    session.models.clear();
                    session.modes.clear();
                    for config in configs {
                        let category = config
                            .category
                            .as_deref()
                            .unwrap_or_default()
                            .to_ascii_lowercase();
                        let name = config.name.to_ascii_lowercase();
                        let options: Vec<ConfigOption> = config
                            .values
                            .iter()
                            .map(|v| ConfigOption {
                                value: v.value.clone(),
                                name: v.name.clone(),
                                description: v.description.clone().unwrap_or_default(),
                            })
                            .collect();
                        if category == "model" || name.contains("model") {
                            session.models = options;
                            session.selected_model = config.current_value.clone();
                            session.model_config_id = config.config_id.clone();
                            if let Some(wanted) = session.requested_model.take()
                                && let Some(req) = SetAcpConfigRequest::from((
                                    &mut *session,
                                    config.config_id.clone(),
                                    wanted,
                                ))
                                .0
                            {
                                requests.write(req);
                            }
                        } else if category == "mode" || name.contains("mode") {
                            session.modes = options;
                            session.selected_mode = config.current_value.clone();
                            session.mode_config_id = config.config_id.clone();
                            if let Some(wanted) = session.requested_mode.take()
                                && let Some(req) = SetAcpConfigRequest::from((
                                    &mut *session,
                                    config.config_id.clone(),
                                    wanted,
                                ))
                                .0
                            {
                                requests.write(req);
                            }
                        }
                    }
                    session.dirty = true;
                }
                ServiceMessage::AcpProposedDiff {
                    sid,
                    path,
                    old_text,
                    new_text,
                    ..
                } if session.active_session_id.as_deref() == Some(sid.as_str()) => {
                    session.messages.push(TranscriptEntry::from((
                        path.as_str(),
                        old_text.as_deref(),
                        new_text.as_str(),
                    )));
                    session.dirty = true;
                }
                ServiceMessage::Shared(event) => <()>::from(SharedEventIngest {
                    event,
                    session: &mut session,
                }),
                ServiceMessage::Error { message } => {
                    session.error_message = Some(message.clone());
                    session.run_status = RunStatusKind::Errored;
                    if session.phase == StartPhase::Starting {
                        session.phase = StartPhase::Error;
                        session.active_session_id = None;
                        session.active_acp_session_id = None;
                        session.pending_prompts.clear();
                    }
                    session.dirty = true;
                }
                _ => {}
            }
        }
    }
}
