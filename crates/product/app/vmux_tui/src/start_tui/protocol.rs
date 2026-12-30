use uuid::Uuid;
use vmux_api::ProcessId;
use vmux_api::json::JsonValue;
use vmux_api::protocol::ClientMessage;
use vmux_api::session::{AssistantBlock, Message};
use vmux_transport::ServiceRequest;

use super::contract::{
    AgentOption, PendingApproval, StartPhase, StartTuiUiState, TranscriptEntry, TranscriptKind,
    WorkspaceSummary,
};
use super::state::StartSession;

pub(super) struct SpawnAcpRequest(pub(super) Option<ServiceRequest>);

impl From<(&mut StartSession, Option<String>)> for SpawnAcpRequest {
    fn from((session, resume_id): (&mut StartSession, Option<String>)) -> Self {
        let Some(agent) = session
            .agents
            .iter()
            .find(|agent| agent.id == session.selected_agent_id)
            .or_else(|| session.agents.first())
            .cloned()
        else {
            return Self(None);
        };
        let sid = format!("tui-{}", Uuid::new_v4());
        session.active_session_id = Some(sid.clone());
        session.active_acp_session_id = resume_id.clone();
        session.phase = StartPhase::Starting;
        session.error_message = None;
        session.dirty = true;
        Self(Some(ServiceRequest(ClientMessage::SpawnAcpAgent {
            sid,
            agent_id: agent.id,
            command: agent.command,
            args: agent.args,
            env: agent.env,
            cwd: session.workspace.clone(),
            anchor: ProcessId::default(),
            mcp_command: None,
            mcp_args: Vec::new(),
            resume_acp_session_id: resume_id,
        })))
    }
}

pub(super) struct ListAcpCatalogRequest(pub(super) Option<ServiceRequest>);

impl From<&mut StartSession> for ListAcpCatalogRequest {
    fn from(session: &mut StartSession) -> Self {
        let Some(agent) = session
            .agents
            .iter()
            .find(|agent| agent.id == session.selected_agent_id)
            .or_else(|| session.agents.first())
            .cloned()
        else {
            return Self(None);
        };
        let request_id = session.next_request_id;
        session.next_request_id = session.next_request_id.saturating_add(1);
        Self(Some(ServiceRequest(ClientMessage::ListAcpSessions {
            request_id,
            agent_id: agent.id,
            agent_name: agent.name,
            command: agent.command,
            args: agent.args,
            env: agent.env,
            cwd: session.workspace.clone(),
        })))
    }
}

pub(super) struct SetAcpConfigRequest(pub(super) Option<ServiceRequest>);

impl From<(&mut StartSession, Option<String>, String)> for SetAcpConfigRequest {
    fn from((session, config_id, value): (&mut StartSession, Option<String>, String)) -> Self {
        let Some(sid) = session.active_session_id.clone() else {
            return Self(None);
        };
        let request_id = session.next_request_id;
        session.next_request_id = session.next_request_id.saturating_add(1);
        Self(Some(ServiceRequest(ClientMessage::AcpSetSessionConfig {
            sid,
            request_id,
            config_id,
            value,
        })))
    }
}

impl From<(&StartSession, bool)> for StartTuiUiState {
    fn from((session, service_connected): (&StartSession, bool)) -> Self {
        Self {
            phase: session.phase,
            workspace: WorkspaceSummary {
                path: session.workspace.clone(),
                git_branch: session.git_branch.clone(),
            },
            agents: session
                .agents
                .iter()
                .map(|agent| AgentOption {
                    id: agent.id.clone(),
                    name: agent.name.clone(),
                    command: agent.command.clone(),
                    installed: agent.installed,
                })
                .collect(),
            selected_agent_id: session.selected_agent_id.clone(),
            models: session.models.clone(),
            selected_model: session.selected_model.clone(),
            model_config_id: session.model_config_id.clone(),
            modes: session.modes.clone(),
            selected_mode: session.selected_mode.clone(),
            mode_config_id: session.mode_config_id.clone(),
            recent_sessions: session.recent_sessions.clone(),
            active_session_id: session.active_session_id.clone(),
            active_acp_session_id: session.active_acp_session_id.clone(),
            session_title: session.session_title.clone(),
            run_status: session.run_status,
            error_message: session.error_message.clone(),
            messages: session.messages.clone(),
            streaming_delta: session.streaming_delta.clone(),
            pending_approval: session.pending_approval.clone(),
            file_suggestions: session.file_suggestions.clone(),
            prompt_history: session.prompt_history.clone(),
            service_connected,
        }
    }
}

impl From<(&str, &str, &JsonValue)> for PendingApproval {
    fn from((call_id, tool_name, args): (&str, &str, &JsonValue)) -> Self {
        let raw = serde_json::to_string_pretty(args).unwrap_or_else(|_| format!("{args:?}"));
        let args_preview = raw.lines().take(12).collect::<Vec<_>>().join("\n");
        Self {
            call_id: call_id.to_owned(),
            tool_name: tool_name.to_owned(),
            args_preview,
        }
    }
}

impl From<(&str, Option<&str>, &str)> for TranscriptEntry {
    fn from((path, old_text, new_text): (&str, Option<&str>, &str)) -> Self {
        let mut lines = Vec::new();
        if let Some(old) = old_text {
            for line in old.lines().take(4) {
                lines.push(format!("- {line}"));
            }
        }
        for line in new_text.lines().take(6) {
            lines.push(format!("+ {line}"));
        }
        Self {
            kind: TranscriptKind::Diff,
            title: path.to_owned(),
            body: lines.join("\n"),
            is_error: false,
        }
    }
}

impl From<&AssistantBlock> for TranscriptEntry {
    fn from(block: &AssistantBlock) -> Self {
        match block {
            AssistantBlock::Text(text) => Self {
                kind: TranscriptKind::Assistant,
                title: String::new(),
                body: text.clone(),
                is_error: false,
            },
            AssistantBlock::Thinking(text) => Self {
                kind: TranscriptKind::Thinking,
                title: "Thinking".to_string(),
                body: text.clone(),
                is_error: false,
            },
            AssistantBlock::ToolUse { name, args, .. } => Self {
                kind: TranscriptKind::ToolUse,
                title: name.clone(),
                body: args.clone(),
                is_error: false,
            },
            AssistantBlock::Subagent(subagent) => Self {
                kind: TranscriptKind::ToolUse,
                title: subagent.title.clone(),
                body: subagent.activity.clone(),
                is_error: false,
            },
            AssistantBlock::Diff {
                path,
                old_text,
                new_text,
                ..
            } => Self::from((path.as_str(), old_text.as_deref(), new_text.as_str())),
            AssistantBlock::Plan { steps } => {
                let body = steps
                    .iter()
                    .map(|step| format!("[{}] {}", step.status, step.content))
                    .collect::<Vec<_>>()
                    .join("\n");
                Self {
                    kind: TranscriptKind::Plan,
                    title: "Plan".to_string(),
                    body,
                    is_error: false,
                }
            }
        }
    }
}

impl<'a> TryFrom<&'a Message> for TranscriptEntry {
    type Error = &'a [AssistantBlock];

    fn try_from(message: &'a Message) -> Result<Self, Self::Error> {
        match message {
            Message::User { text, .. } => Ok(Self {
                kind: TranscriptKind::User,
                title: String::new(),
                body: text.clone(),
                is_error: false,
            }),
            Message::Assistant { blocks } => Err(blocks.as_slice()),
            Message::ToolResult {
                call_id,
                content,
                is_error,
            } => Ok(Self {
                kind: TranscriptKind::ToolResult,
                title: call_id.clone(),
                body: content.clone(),
                is_error: *is_error,
            }),
        }
    }
}
