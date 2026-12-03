use vmux_api::BinEvent;
use vmux_api::protocol::ApprovalDecision;

pub const START_PAGE_URL: &str = "vmux://start/";
pub const SESSIONS_PAGE_URL: &str = "vmux://sessions/";

pub const START_PERMISSIONS: &[&str] = &[
    vmux_api::PageReady::PERMISSION,
    StartTuiUiState::PERMISSION,
    StartInitRequest::PERMISSION,
    StartSubmitPromptRequest::PERMISSION,
    StartSelectAgentRequest::PERMISSION,
    StartSelectModelRequest::PERMISSION,
    StartSelectModeRequest::PERMISSION,
    StartResumeSessionRequest::PERMISSION,
    StartCancelTurnRequest::PERMISSION,
    StartApproveToolRequest::PERMISSION,
    StartFileQueryRequest::PERMISSION,
    StartNewSessionRequest::PERMISSION,
    StartClearTranscriptRequest::PERMISSION,
    StartExitRequest::PERMISSION,
];

#[vmux_api::contract(Copy, Eq, Default)]
pub enum StartPhase {
    #[default]
    Welcome,
    Starting,
    Active,
    Error,
}

#[vmux_api::contract(Copy, Eq, Default)]
pub enum RunStatusKind {
    #[default]
    Idle,
    Streaming,
    Interrupted,
    Errored,
}

#[vmux_api::contract(Copy, Eq, Default)]
pub enum TranscriptKind {
    #[default]
    User,
    Assistant,
    Thinking,
    ToolUse,
    ToolResult,
    Diff,
    Plan,
    Error,
}

#[vmux_api::contract(Default, Eq)]
pub struct WorkspaceSummary {
    pub path: String,
    pub git_branch: Option<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct AgentOption {
    pub id: String,
    pub name: String,
    pub command: String,
    pub installed: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct ConfigOption {
    pub value: String,
    pub name: String,
    pub description: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct RecentSessionEntry {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub updated_at: String,
    pub agent_id: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct PendingApproval {
    pub call_id: String,
    pub tool_name: String,
    pub args_preview: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct TranscriptEntry {
    pub kind: TranscriptKind,
    pub title: String,
    pub body: String,
    pub is_error: bool,
}

#[vmux_api::ui_state(Default)]
pub struct StartTuiUiState {
    pub phase: StartPhase,
    pub workspace: WorkspaceSummary,
    pub agents: Vec<AgentOption>,
    pub selected_agent_id: String,
    pub models: Vec<ConfigOption>,
    pub selected_model: String,
    pub model_config_id: Option<String>,
    pub modes: Vec<ConfigOption>,
    pub selected_mode: String,
    pub mode_config_id: Option<String>,
    pub recent_sessions: Vec<RecentSessionEntry>,
    pub active_session_id: Option<String>,
    pub active_acp_session_id: Option<String>,
    pub session_title: String,
    pub run_status: RunStatusKind,
    pub error_message: Option<String>,
    pub messages: Vec<TranscriptEntry>,
    pub streaming_delta: String,
    pub pending_approval: Option<PendingApproval>,
    pub file_suggestions: Vec<String>,
    pub prompt_history: Vec<String>,
    pub service_connected: bool,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct StartInitRequest {
    pub workspace: String,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub mode: Option<String>,
    pub resume: Option<String>,
    pub resume_latest: bool,
    pub initial_prompt: Option<String>,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct StartSubmitPromptRequest {
    pub text: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct StartSelectAgentRequest {
    pub agent_id: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct StartSelectModelRequest {
    pub value: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct StartSelectModeRequest {
    pub value: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct StartResumeSessionRequest {
    pub acp_session_id: String,
}

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct StartCancelTurnRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct StartApproveToolRequest {
    pub call_id: String,
    pub decision: ApprovalDecision,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct StartFileQueryRequest {
    pub query: String,
}

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct StartNewSessionRequest;

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct StartClearTranscriptRequest;

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct StartExitRequest;
