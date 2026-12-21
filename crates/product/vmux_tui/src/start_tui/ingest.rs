use bevy::prelude::*;
use vmux_api::protocol::{
    AcpSessionConfig, AgentRunStatus, ClientMessage, ServiceMessage, SharedEvent, SharedMessage,
};
use vmux_ecs::service::{ServiceInbound, ServiceMessageIngressSet, ServiceRequest};

use super::contract::{
    ConfigOption, PendingApproval, RecentSessionEntry, RunStatusKind, StartPhase, TranscriptEntry,
    TranscriptKind,
};
use super::protocol::StartSessionSender;
use super::state::StartSession;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct StartIngestSet;

pub(super) struct StartIngestPlugin;

impl Plugin for StartIngestPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            ingest
                .in_set(StartIngestSet)
                .after(ServiceMessageIngressSet),
        );
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct StartServiceIngest<'w> {
    sender: StartSessionSender<'w>,
}

impl StartServiceIngest<'_> {
    fn apply_service_message(&mut self, session: &mut StartSession, message: &ServiceMessage) {
        match message {
            ServiceMessage::AcpSessionTitleUpdated { sid, title }
                if session.active_session_id.as_deref() == Some(sid.as_str()) =>
            {
                session.session_title = title.clone();
                session.dirty = true;
            }
            ServiceMessage::AcpSessionConfigState { sid, configs } => {
                if session.active_session_id.as_deref() != Some(sid.as_str()) {
                    return;
                }
                self.apply_configs(session, configs);
            }
            ServiceMessage::AcpProposedDiff {
                sid,
                path,
                old_text,
                new_text,
                ..
            } => {
                if session.active_session_id.as_deref() != Some(sid.as_str()) {
                    return;
                }
                session.messages.push(TranscriptEntry {
                    kind: TranscriptKind::Diff,
                    title: path.clone(),
                    body: TranscriptEntry::diff_preview(old_text.as_deref(), new_text),
                    is_error: false,
                });
                session.dirty = true;
            }
            ServiceMessage::Shared(event) => SharedEventIngest(event).apply(session),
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

    fn apply_configs(&mut self, session: &mut StartSession, configs: &[AcpSessionConfig]) {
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
                if let Some(wanted) = session.requested_model.take() {
                    self.sender
                        .send_config(session, config.config_id.clone(), wanted);
                }
            } else if category == "mode" || name.contains("mode") {
                session.modes = options;
                session.selected_mode = config.current_value.clone();
                session.mode_config_id = config.config_id.clone();
                if let Some(wanted) = session.requested_mode.take() {
                    self.sender
                        .send_config(session, config.config_id.clone(), wanted);
                }
            }
        }
        session.dirty = true;
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct StartSessionIngest<'w> {
    sender: StartSessionSender<'w>,
}

impl StartSessionIngest<'_> {
    fn apply_catalog(
        &mut self,
        session: &mut StartSession,
        agent_id: &str,
        sessions: &[vmux_api::protocol::AcpProviderSession],
    ) {
        if agent_id != session.selected_agent_id {
            return;
        }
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
                agent_id: agent_id.to_string(),
            })
            .collect();
        if session.resume_latest && session.active_session_id.is_none() {
            session.resume_latest = false;
            let latest = session.recent_sessions.first().map(|item| item.id.clone());
            self.sender.send_spawn(session, latest);
        }
        session.dirty = true;
    }

    fn apply_session_created(
        &mut self,
        session: &mut StartSession,
        sid: &str,
        acp_session_id: &str,
    ) {
        if session.active_session_id.as_deref() != Some(sid) {
            return;
        }
        session.active_acp_session_id = Some(acp_session_id.to_string());
        session.phase = StartPhase::Active;
        let queued = std::mem::take(&mut session.pending_prompts);
        for prompt in queued {
            session.run_status = RunStatusKind::Streaming;
            let preferred_mode =
                (!session.selected_mode.is_empty()).then(|| session.selected_mode.clone());
            self.sender
                .requests
                .write(ServiceRequest(ClientMessage::Shared(
                    SharedMessage::AgentInput {
                        sid: sid.to_string(),
                        text: prompt,
                        context: None,
                        attachments: Vec::new(),
                        preferred_mode,
                    },
                )));
        }
        session.dirty = true;
    }
}

#[derive(Clone, Copy)]
struct SharedEventIngest<'a>(&'a SharedEvent);

impl SharedEventIngest<'_> {
    fn apply(self, session: &mut StartSession) {
        match self.0 {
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
                    let finished = std::mem::take(&mut session.streaming_delta);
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
                session.pending_approval = Some(PendingApproval {
                    call_id: call_id.clone(),
                    tool_name: name.clone(),
                    args_preview: PendingApproval::args_preview(args),
                });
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
                session.messages = TranscriptEntry::flatten_messages(messages);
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

fn ingest(
    mut inbound: MessageReader<ServiceInbound>,
    mut sessions: Query<&mut StartSession>,
    mut service: ParamSet<(StartServiceIngest, StartSessionIngest)>,
) {
    for message in inbound.read() {
        for mut session in &mut sessions {
            match &message.0 {
                ServiceMessage::AcpSessionCatalog {
                    agent_id, sessions, ..
                } => service.p1().apply_catalog(&mut session, agent_id, sessions),
                ServiceMessage::AcpSessionCreated {
                    sid,
                    acp_session_id,
                } => service
                    .p1()
                    .apply_session_created(&mut session, sid, acp_session_id),
                other => service.p0().apply_service_message(&mut session, other),
            }
        }
    }
}
