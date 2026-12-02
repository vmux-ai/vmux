use uuid::Uuid;
use vmux_api::ProcessId;
use vmux_api::protocol::{AcpSessionConfig, ClientMessage};
use vmux_api::session::{AssistantBlock, Message};

use crate::start_tui::contract::{
    AgentOption, ConfigOption, StartPhase, StartTuiUiState, TranscriptEntry, TranscriptKind,
    WorkspaceSummary,
};
use crate::start_tui::state::StartSession;

pub(crate) struct StartProtocol;

impl StartProtocol {
    pub(crate) fn spawn_message(
        session: &mut StartSession,
        resume_id: Option<String>,
    ) -> Option<ClientMessage> {
        let agent = session.selected_agent()?.clone();
        let sid = format!("tui-{}", Uuid::new_v4());
        session.active_session_id = Some(sid.clone());
        session.active_acp_session_id = resume_id.clone();
        session.phase = StartPhase::Starting;
        session.error_message = None;
        session.dirty = true;
        Some(ClientMessage::SpawnAcpAgent {
            sid,
            agent_id: agent.id,
            command: agent.command,
            args: agent.args,
            env: agent.env,
            cwd: session.workspace.clone(),
            anchor: ProcessId::new(),
            mcp_command: None,
            mcp_args: Vec::new(),
            resume_acp_session_id: resume_id,
        })
    }

    pub(crate) fn catalog_message(session: &mut StartSession) -> Option<ClientMessage> {
        let agent = session.selected_agent()?.clone();
        let request_id = session.next_id();
        Some(ClientMessage::ListAcpSessions {
            request_id,
            agent_id: agent.id,
            agent_name: agent.name,
            command: agent.command,
            args: agent.args,
            env: agent.env,
            cwd: session.workspace.clone(),
        })
    }

    pub(crate) fn apply_configs(
        session: &mut StartSession,
        configs: &[AcpSessionConfig],
        out: &mut Vec<ClientMessage>,
    ) {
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
                .map(|value| ConfigOption {
                    value: value.value.clone(),
                    name: value.name.clone(),
                    description: value.description.clone().unwrap_or_default(),
                })
                .collect();
            if category == "model" || name.contains("model") {
                session.models = options;
                session.selected_model = config.current_value.clone();
                session.model_config_id = config.config_id.clone();
                if let Some(wanted) = session.requested_model.take()
                    && let Some(sid) = session.active_session_id.clone()
                {
                    let request_id = session.next_id();
                    out.push(ClientMessage::AcpSetSessionConfig {
                        sid,
                        request_id,
                        config_id: config.config_id.clone(),
                        value: wanted,
                    });
                }
            } else if category == "mode" || name.contains("mode") {
                session.modes = options;
                session.selected_mode = config.current_value.clone();
                session.mode_config_id = config.config_id.clone();
                if let Some(wanted) = session.requested_mode.take()
                    && let Some(sid) = session.active_session_id.clone()
                {
                    let request_id = session.next_id();
                    out.push(ClientMessage::AcpSetSessionConfig {
                        sid,
                        request_id,
                        config_id: config.config_id.clone(),
                        value: wanted,
                    });
                }
            }
        }
        session.dirty = true;
    }

    pub(crate) fn project(session: &StartSession, service_connected: bool) -> StartTuiUiState {
        StartTuiUiState {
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

    pub(crate) fn flatten_messages(messages: &[Message]) -> Vec<TranscriptEntry> {
        let mut entries = Vec::new();
        for message in messages {
            match message {
                Message::User { text, .. } => entries.push(TranscriptEntry {
                    kind: TranscriptKind::User,
                    title: String::new(),
                    body: text.clone(),
                    is_error: false,
                }),
                Message::Assistant { blocks } => {
                    for block in blocks {
                        Self::push_block(&mut entries, block);
                    }
                }
                Message::ToolResult {
                    call_id,
                    content,
                    is_error,
                } => entries.push(TranscriptEntry {
                    kind: TranscriptKind::ToolResult,
                    title: call_id.clone(),
                    body: content.clone(),
                    is_error: *is_error,
                }),
            }
        }
        entries
    }

    pub(crate) fn args_preview(args: &vmux_api::json::JsonValue) -> String {
        let raw = serde_json::to_string_pretty(args).unwrap_or_else(|_| format!("{args:?}"));
        raw.lines().take(12).collect::<Vec<_>>().join("\n")
    }

    pub(crate) fn diff_preview(old_text: Option<&str>, new_text: &str) -> String {
        let mut lines = Vec::new();
        if let Some(old) = old_text {
            for line in old.lines().take(4) {
                lines.push(format!("- {line}"));
            }
        }
        for line in new_text.lines().take(6) {
            lines.push(format!("+ {line}"));
        }
        lines.join("\n")
    }

    fn push_block(entries: &mut Vec<TranscriptEntry>, block: &AssistantBlock) {
        match block {
            AssistantBlock::Text(text) => entries.push(TranscriptEntry {
                kind: TranscriptKind::Assistant,
                title: String::new(),
                body: text.clone(),
                is_error: false,
            }),
            AssistantBlock::Thinking(text) => entries.push(TranscriptEntry {
                kind: TranscriptKind::Thinking,
                title: "Thinking".to_string(),
                body: text.clone(),
                is_error: false,
            }),
            AssistantBlock::ToolUse { name, args, .. } => entries.push(TranscriptEntry {
                kind: TranscriptKind::ToolUse,
                title: name.clone(),
                body: args.clone(),
                is_error: false,
            }),
            AssistantBlock::Subagent(subagent) => entries.push(TranscriptEntry {
                kind: TranscriptKind::ToolUse,
                title: subagent.title.clone(),
                body: subagent.activity.clone(),
                is_error: false,
            }),
            AssistantBlock::Diff {
                path,
                old_text,
                new_text,
                ..
            } => entries.push(TranscriptEntry {
                kind: TranscriptKind::Diff,
                title: path.clone(),
                body: Self::diff_preview(old_text.as_deref(), new_text),
                is_error: false,
            }),
            AssistantBlock::Plan { steps } => {
                let body = steps
                    .iter()
                    .map(|step| format!("[{}] {}", step.status, step.content))
                    .collect::<Vec<_>>()
                    .join("\n");
                entries.push(TranscriptEntry {
                    kind: TranscriptKind::Plan,
                    title: "Plan".to_string(),
                    body,
                    is_error: false,
                });
            }
        }
    }
}
