use vmux_api::chat::{ChatItem, ResumableSessionEntry, SlashCommand, SlashCommandEntry};
use vmux_api::command_bar::CommandBarResultItem;
use vmux_api::mcp::McpServerEntry;
use vmux_api::open_target::OpenTarget;
use vmux_api::prompt_media::{ChatMediaEntry, PromptComposerAttachment, PromptMediaOption};
use vmux_api::protocol::{AcpModeOption, ApprovalDecision};
use vmux_api::session::ModelOptionEntry;

use super::super::model::{LiveViewPolicy, SessionMcpScope};
use vmux_ecs::event::{ProjectBranch as ChatBranch, ProjectRow};

#[vmux_api::contract(Default, Eq)]
pub struct ComposerContext {
    pub cwd: String,
    pub workspace_name: String,
    pub workspace_selected: bool,
    pub is_git_repo: bool,
    pub is_worktree: bool,
    pub branch: String,
    pub base_ref: String,
    pub uncommitted: u32,
    pub ahead: u32,
    pub can_manage_workspace: bool,
    pub auto_allow_count: u32,
    pub projects: Vec<ProjectRow>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ModeState {
    pub current_mode_id: String,
    pub modes: Vec<AcpModeOption>,
}

#[vmux_api::ui_event(Default)]
pub struct SelectMode {
    pub mode_id: String,
}

#[vmux_api::ui_event]
pub struct ChatHistoryMoreRequest;

#[vmux_api::ui_event]
pub struct ChatToolFileOpen {
    pub url: String,
    pub width: f64,
    pub open: Option<OpenTarget>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatTranscriptState {
    pub generation: u64,
    pub request_id: u64,
    pub prepend_revision: u64,
    pub items: Vec<ChatItem>,
    pub loaded_start: u32,
    pub total: u32,
    pub loading: bool,
    #[serde(default)]
    pub has_older: bool,
    #[serde(default)]
    pub active_subagents: u32,
    #[serde(default)]
    pub active_tasks: u32,
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatHistoryStatus {
    pub session: String,
    pub has_older: bool,
    pub loading: bool,
}

#[vmux_api::ui_event(Default)]
pub struct ChatSubmit {
    pub text: String,
}

#[vmux_api::ui_event(Default)]
pub struct ChatDraftChanged {
    pub text: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatComposerDraft {
    pub text: String,
}

#[vmux_api::ui_event(Default)]
pub struct ChatRemoveAttachment {
    pub path: String,
}

#[vmux_api::ui_event(Default)]
pub struct ChatChoiceSelected {
    pub index: u32,
}

#[vmux_api::ui_event(Default)]
pub struct ChatApproval {
    pub call_id: String,
    pub decision: ApprovalDecision,
}

#[vmux_api::ui_event]
pub struct ChatCancel;

#[vmux_api::ui_event]
pub struct ChatStop;

#[vmux_api::ui_event]
pub struct ChatResume;

#[vmux_api::ui_event]
pub struct ChatRetrySession;

#[vmux_api::ui_event]
pub struct ChatClearQueue;

#[vmux_api::ui_event(Default)]
pub struct ChatCancelQueuedPrompt {
    pub id: u64,
}

#[vmux_api::ui_event]
pub struct ChatEscape;

#[vmux_api::ui_event]
pub struct ChatDismissSelectorRequest;

#[vmux_api::ui_event(Default)]
pub struct ChatSlashCommandRequest {
    pub command: SlashCommand,
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatComposerEffect {
    pub revision: u64,
    pub draft: String,
    pub focus: bool,
}

#[vmux_api::contract(Copy, Eq)]
pub struct ChatPromptFocusEffect {
    pub revision: u64,
}

#[vmux_api::contract(Copy, Eq)]
pub enum ChatListKind {
    Approval,
    Choice,
    Composer,
    Media,
    Mcp,
    Session,
    Model,
    Command,
}

impl ChatListKind {
    pub const fn is_selector(self) -> bool {
        !matches!(self, Self::Approval | Self::Choice | Self::Composer)
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatSelectorState {
    pub active: Option<ChatListKind>,
    pub key_context: Vec<String>,
    pub commands: Vec<SlashCommandEntry>,
    pub models: Vec<ModelOptionEntry>,
    pub mcp_servers: Vec<McpServerEntry>,
}

#[vmux_api::contract(Copy, Eq)]
pub struct ChatListSelectionState {
    pub kind: ChatListKind,
    pub index: u32,
}

#[vmux_api::ui_event(Default)]
pub struct ChatListSelectionChanged {
    pub index: u32,
}

#[vmux_api::ui_event(Default)]
pub struct ChatListChooseRequest {
    pub index: u32,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub struct LiveViewState {
    pub terminal: bool,
    pub editor: bool,
    pub browser: bool,
}

impl From<LiveViewPolicy> for LiveViewState {
    fn from(policy: LiveViewPolicy) -> Self {
        Self {
            terminal: policy.terminal,
            editor: policy.editor,
            browser: policy.browser,
        }
    }
}

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct SetLiveViewPolicy {
    pub terminal: bool,
    pub editor: bool,
    pub browser: bool,
}

impl From<LiveViewPolicy> for SetLiveViewPolicy {
    fn from(policy: LiveViewPolicy) -> Self {
        Self {
            terminal: policy.terminal,
            editor: policy.editor,
            browser: policy.browser,
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct SessionMcpScopeState {
    pub disabled_servers: Vec<String>,
}

impl From<&SessionMcpScope> for SessionMcpScopeState {
    fn from(scope: &SessionMcpScope) -> Self {
        Self {
            disabled_servers: scope.disabled_servers.clone(),
        }
    }
}

#[vmux_api::ui_event(Default, Eq)]
pub struct ToggleSessionMcpServer {
    pub id: String,
}

#[vmux_api::contract(Copy, Eq)]
pub enum ChatComposerMenuKind {
    Effort,
    Permission,
    Project,
    Branch,
    LiveView,
}

#[vmux_api::ui_event(Default)]
pub struct ChatComposerMenuRequest {
    pub menu: Option<ChatComposerMenuKind>,
    pub index: u32,
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatComposerMenuState {
    pub menu: Option<ChatComposerMenuKind>,
    pub index: u32,
}

#[vmux_api::ui_event]
pub struct ChatSelectWorkspace;

#[vmux_api::ui_event]
pub struct ChatBranchesRequest;

#[vmux_api::contract(Default)]
pub struct ChatBranchesState {
    pub request_id: u64,
    pub project: String,
    pub branches: Vec<ChatBranch>,
    pub loading: bool,
}

#[vmux_api::contract(Default)]
pub struct ChatMediaState {
    pub request_id: u64,
    pub query: String,
    pub entries: Vec<ChatMediaEntry>,
    pub loading: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatComposerMedia {
    pub options: Vec<PromptMediaOption>,
    pub attachments: Vec<PromptComposerAttachment>,
}

#[vmux_api::ui_event(Default)]
pub struct ChatMediaQueryRequest {
    pub query: String,
}

#[vmux_api::contract(Default)]
pub struct ChatResumeState {
    pub request_id: u64,
    pub query: String,
    pub sessions: Vec<ResumableSessionEntry>,
    pub rows: Vec<CommandBarResultItem>,
    pub total: u32,
    pub loading: bool,
    pub active: bool,
}

#[vmux_api::ui_event(Default)]
pub struct ChatResumeQueryRequest {
    pub active: bool,
    pub query: String,
}

#[vmux_api::ui_event(Default)]
pub struct ChatGoToBranch {
    pub project: String,
    pub branch: String,
    #[serde(default)]
    pub checkout: String,
}

#[vmux_api::contract(Default)]
pub struct ModelState {
    pub current_model_id: String,
    pub current_model_name: String,
    pub default_model_id: String,
    pub models: Vec<ModelOptionEntry>,
    pub agent_key: String,
    pub effort_current: String,
    pub effort_default: String,
    pub effort_levels: Vec<String>,
}

#[vmux_api::ui_event(Default)]
pub struct SelectModel {
    pub model_id: String,
}

#[vmux_api::ui_event(Default)]
pub struct SetAgentEffort {
    pub agent_key: String,
    pub level: String,
}
