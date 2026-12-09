use std::path::Path;

use bevy::prelude::*;

use crate::driver::start_fs::WorkspaceProbe;

use super::contract::{
    ConfigOption, PendingApproval, RecentSessionEntry, RunStatusKind, StartInitRequest, StartPhase,
    TranscriptEntry, TranscriptKind,
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ConfiguredAgent {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub installed: bool,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct StartSession {
    pub workspace: String,
    pub git_branch: Option<String>,
    pub agents: Vec<ConfiguredAgent>,
    pub selected_agent_id: String,
    pub requested_model: Option<String>,
    pub requested_mode: Option<String>,
    pub resume_latest: bool,
    pub pending_prompts: Vec<String>,
    pub active_session_id: Option<String>,
    pub active_acp_session_id: Option<String>,
    pub session_title: String,
    pub phase: StartPhase,
    pub run_status: RunStatusKind,
    pub error_message: Option<String>,
    pub models: Vec<ConfigOption>,
    pub selected_model: String,
    pub model_config_id: Option<String>,
    pub modes: Vec<ConfigOption>,
    pub selected_mode: String,
    pub mode_config_id: Option<String>,
    pub recent_sessions: Vec<RecentSessionEntry>,
    pub messages: Vec<TranscriptEntry>,
    pub streaming_delta: String,
    pub pending_approval: Option<PendingApproval>,
    pub file_suggestions: Vec<String>,
    pub prompt_history: Vec<String>,
    pub next_request_id: u64,
    pub last_service_connected: Option<bool>,
    pub dirty: bool,
}

impl StartSession {
    pub(crate) fn from_init(request: &StartInitRequest) -> Self {
        let agents = WorkspaceProbe::load_agents();
        let selected_agent_id = request
            .agent
            .as_deref()
            .and_then(|wanted| agents.iter().find(|a| a.id.eq_ignore_ascii_case(wanted)))
            .or_else(|| agents.iter().find(|a| a.installed))
            .or_else(|| agents.first())
            .map_or_else(|| "claude".to_string(), |agent| agent.id.clone());
        let workspace = if request.workspace.trim().is_empty() {
            std::env::current_dir()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_else(|_| ".".to_string())
        } else {
            request.workspace.clone()
        };
        let git_branch = WorkspaceProbe::git_branch(Path::new(&workspace));
        let mut session = Self {
            workspace,
            git_branch,
            agents,
            selected_agent_id,
            requested_model: request.model.clone(),
            requested_mode: request.mode.clone(),
            resume_latest: request.resume_latest,
            pending_prompts: request.initial_prompt.clone().into_iter().collect(),
            active_session_id: None,
            active_acp_session_id: request.resume.clone(),
            session_title: String::new(),
            phase: StartPhase::Welcome,
            run_status: RunStatusKind::Idle,
            error_message: None,
            models: Vec::new(),
            selected_model: request.model.clone().unwrap_or_default(),
            model_config_id: None,
            modes: Vec::new(),
            selected_mode: request.mode.clone().unwrap_or_default(),
            mode_config_id: None,
            recent_sessions: Vec::new(),
            messages: Vec::new(),
            streaming_delta: String::new(),
            pending_approval: None,
            file_suggestions: Vec::new(),
            prompt_history: Vec::new(),
            next_request_id: 1,
            last_service_connected: None,
            dirty: true,
        };
        if let Some(prompt) = request.initial_prompt.as_ref() {
            StartSessionMut(&mut session).record_prompt(prompt);
        }
        session
    }
}

pub(crate) struct StartSessionMut<'a>(pub(crate) &'a mut StartSession);

impl StartSessionMut<'_> {
    pub(crate) fn selected_agent(&self) -> Option<&ConfiguredAgent> {
        self.0
            .agents
            .iter()
            .find(|agent| agent.id == self.0.selected_agent_id)
            .or_else(|| self.0.agents.first())
    }

    pub(crate) fn next_id(&mut self) -> u64 {
        let id = self.0.next_request_id;
        self.0.next_request_id = self.0.next_request_id.saturating_add(1);
        id
    }

    pub(crate) fn record_prompt(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.0.prompt_history.last().map(String::as_str) != Some(trimmed) {
            self.0.prompt_history.push(trimmed.to_string());
        }
        self.0.messages.push(TranscriptEntry {
            kind: TranscriptKind::User,
            title: String::new(),
            body: trimmed.to_string(),
            is_error: false,
        });
    }
}
