use uuid::Uuid;
use vmux_api::ProcessId;
use vmux_api::json::JsonValue;
use vmux_api::protocol::{AcpSessionConfig, ClientMessage};
use vmux_api::session::{AssistantBlock, Message};

use super::contract::{
    AgentOption, ConfigOption, PendingApproval, StartPhase, StartTuiUiState, TranscriptEntry,
    TranscriptKind, WorkspaceSummary,
};
use super::state::{StartSession, StartSessionMut};

impl StartSessionMut<'_> {
    pub(crate) fn spawn_message(&mut self, resume_id: Option<String>) -> Option<ClientMessage> {
        let agent = self.selected_agent()?.clone();
        let sid = format!("tui-{}", Uuid::new_v4());
        self.0.active_session_id = Some(sid.clone());
        self.0.active_acp_session_id = resume_id.clone();
        self.0.phase = StartPhase::Starting;
        self.0.error_message = None;
        self.0.dirty = true;
        Some(ClientMessage::SpawnAcpAgent {
            sid,
            agent_id: agent.id,
            command: agent.command,
            args: agent.args,
            env: agent.env,
            cwd: self.0.workspace.clone(),
            anchor: ProcessId::new(),
            mcp_command: None,
            mcp_args: Vec::new(),
            resume_acp_session_id: resume_id,
        })
    }

    pub(crate) fn catalog_message(&mut self) -> Option<ClientMessage> {
        let agent = self.selected_agent()?.clone();
        let request_id = self.next_id();
        Some(ClientMessage::ListAcpSessions {
            request_id,
            agent_id: agent.id,
            agent_name: agent.name,
            command: agent.command,
            args: agent.args,
            env: agent.env,
            cwd: self.0.workspace.clone(),
        })
    }

    pub(crate) fn apply_configs(
        &mut self,
        configs: &[AcpSessionConfig],
        out: &mut Vec<ClientMessage>,
    ) {
        self.0.models.clear();
        self.0.modes.clear();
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
                self.0.models = options;
                self.0.selected_model = config.current_value.clone();
                self.0.model_config_id = config.config_id.clone();
                let wanted = self.0.requested_model.take();
                self.push_config_request(config.config_id.clone(), wanted, out);
            } else if category == "mode" || name.contains("mode") {
                self.0.modes = options;
                self.0.selected_mode = config.current_value.clone();
                self.0.mode_config_id = config.config_id.clone();
                let wanted = self.0.requested_mode.take();
                self.push_config_request(config.config_id.clone(), wanted, out);
            }
        }
        self.0.dirty = true;
    }

    fn push_config_request(
        &mut self,
        config_id: Option<String>,
        wanted: Option<String>,
        out: &mut Vec<ClientMessage>,
    ) {
        let (Some(value), Some(sid)) = (wanted, self.0.active_session_id.clone()) else {
            return;
        };
        let request_id = self.next_id();
        out.push(ClientMessage::AcpSetSessionConfig {
            sid,
            request_id,
            config_id,
            value,
        });
    }
}

impl StartTuiUiState {
    pub(crate) fn project(session: &StartSession, service_connected: bool) -> Self {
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

impl PendingApproval {
    pub(crate) fn args_preview(args: &JsonValue) -> String {
        let raw = serde_json::to_string_pretty(args).unwrap_or_else(|_| format!("{args:?}"));
        raw.lines().take(12).collect::<Vec<_>>().join("\n")
    }
}

impl TranscriptEntry {
    pub(crate) fn flatten_messages(messages: &[Message]) -> Vec<Self> {
        let mut entries = Vec::new();
        for message in messages {
            match message {
                Message::User { text, .. } => {
                    entries.push(Self::plain(
                        TranscriptKind::User,
                        String::new(),
                        text.clone(),
                    ));
                }
                Message::Assistant { blocks } => {
                    for block in blocks {
                        Self::push_block(&mut entries, block);
                    }
                }
                Message::ToolResult {
                    call_id,
                    content,
                    is_error,
                } => entries.push(Self {
                    kind: TranscriptKind::ToolResult,
                    title: call_id.clone(),
                    body: content.clone(),
                    is_error: *is_error,
                }),
            }
        }
        entries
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

    fn push_block(entries: &mut Vec<Self>, block: &AssistantBlock) {
        let entry = match block {
            AssistantBlock::Text(text) => {
                Self::plain(TranscriptKind::Assistant, String::new(), text.clone())
            }
            AssistantBlock::Thinking(text) => Self::plain(
                TranscriptKind::Thinking,
                "Thinking".to_string(),
                text.clone(),
            ),
            AssistantBlock::ToolUse { name, args, .. } => {
                Self::plain(TranscriptKind::ToolUse, name.clone(), args.clone())
            }
            AssistantBlock::Subagent(subagent) => Self::plain(
                TranscriptKind::ToolUse,
                subagent.title.clone(),
                subagent.activity.clone(),
            ),
            AssistantBlock::Diff {
                path,
                old_text,
                new_text,
                ..
            } => Self::plain(
                TranscriptKind::Diff,
                path.clone(),
                Self::diff_preview(old_text.as_deref(), new_text),
            ),
            AssistantBlock::Plan { steps } => {
                let body = steps
                    .iter()
                    .map(|step| format!("[{}] {}", step.status, step.content))
                    .collect::<Vec<_>>()
                    .join("\n");
                Self::plain(TranscriptKind::Plan, "Plan".to_string(), body)
            }
        };
        entries.push(entry);
    }

    fn plain(kind: TranscriptKind, title: String, body: String) -> Self {
        Self {
            kind,
            title,
            body,
            is_error: false,
        }
    }
}
