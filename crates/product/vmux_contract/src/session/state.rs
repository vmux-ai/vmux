use std::collections::HashSet;

use vmux_api::mcp::McpServersUiState;
use vmux_api::session::PlanSnapshot;

use super::event::{
    ChatAttachments, ChatBranchesState, ChatComposerDraft, ChatComposerEffect, ChatComposerMedia,
    ChatComposerMenuState, ChatHistoryStatus, ChatListSelectionState, ChatMediaState,
    ChatPromptFocusEffect, ChatResumeState, ChatSelectorState, ChatSnapshot, ChatTranscriptState,
    ChatViewportState, ComposerContext, LiveViewState, ModeState, ModelState,
    ProviderSessionTarget, SessionDirectorySelection, SessionMcpScopeState, SessionRepositories,
    SessionRepository,
};
use super::summary::{CatalogSnapshot, SessionFilter, SessionSummary, StageGroup, StageSummary};

#[vmux_api::ui_state(Eq)]
pub struct ManagerUiState {
    pub loading: bool,
    pub snapshot: CatalogSnapshot,
    pub query: String,
    pub filters: Vec<SessionFilter>,
    pub filter_ids: Vec<u64>,
    pub selected_ids: HashSet<String>,
    pub grid: bool,
    pub leaving_ids: HashSet<String>,
    pub restorable: Vec<ProviderSessionTarget>,
    pub repositories: SessionRepositories,
    pub agent_options: Vec<(String, usize)>,
    pub project_options: Vec<(String, usize)>,
    pub category_groups: Vec<StageGroup>,
    pub groups: Vec<StageGroup>,
    pub selected_stage: Option<String>,
    pub selected_archived: bool,
    pub archived_count: usize,
    pub filter_requested: bool,
    pub filter_needle: String,
    pub visible_sessions: bool,
    pub visible_ids: HashSet<String>,
}

impl Default for ManagerUiState {
    fn default() -> Self {
        Self {
            loading: true,
            snapshot: Default::default(),
            query: Default::default(),
            filters: Default::default(),
            filter_ids: Default::default(),
            selected_ids: Default::default(),
            grid: Default::default(),
            leaving_ids: Default::default(),
            restorable: Default::default(),
            repositories: Default::default(),
            agent_options: Default::default(),
            project_options: Default::default(),
            category_groups: Default::default(),
            groups: Default::default(),
            selected_stage: Default::default(),
            selected_archived: Default::default(),
            archived_count: Default::default(),
            filter_requested: Default::default(),
            filter_needle: Default::default(),
            visible_sessions: Default::default(),
            visible_ids: Default::default(),
        }
    }
}

#[vmux_api::ui_state_patch(Default)]
pub struct SessionCatalogUiStatePatch {
    pub catalog: Option<Box<CatalogSnapshot>>,
    pub repositories: Option<Box<SessionRepositories>>,
    pub loading: Option<bool>,
}

#[vmux_api::ui_state(patch = SessionCatalogUiStatePatch, version = 3)]
pub struct SessionCatalogUiState {
    pub catalog: CatalogSnapshot,
    pub repositories: SessionRepositories,
    pub loading: bool,
}

impl Default for SessionCatalogUiState {
    fn default() -> Self {
        Self {
            catalog: CatalogSnapshot::default(),
            repositories: SessionRepositories::default(),
            loading: true,
        }
    }
}

impl vmux_api::UiStateProjection<SessionCatalogUiStatePatch> for SessionCatalogUiState {
    fn apply(&mut self, patch: SessionCatalogUiStatePatch) {
        if let Some(catalog) = patch.catalog {
            self.catalog = *catalog;
        }
        if let Some(repositories) = patch.repositories {
            self.repositories = *repositories;
        }
        if let Some(loading) = patch.loading {
            self.loading = loading;
        }
    }
}

impl SessionCatalogUiState {
    pub fn session(&self, id: &str) -> Option<&SessionSummary> {
        self.catalog
            .sessions
            .iter()
            .find(|session| session.id == id)
    }
}

#[vmux_api::ui_state(Default, Eq, version = 4)]
pub struct SessionDetailUiState {
    pub session: Option<SessionSummary>,
    pub repository: Option<SessionRepository>,
    pub stages: Vec<StageSummary>,
    pub navigation: Navigation,
    pub pending_provider: Option<PendingProvider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanSnapshot>,
}

#[vmux_api::contract(Default, Eq)]
pub struct PendingProvider {
    pub kind: String,
    pub sid: String,
    pub failed: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct Navigation {
    pub projects: Vec<NavigationProject>,
    pub sessions: Vec<NavigationSession>,
}

#[vmux_api::contract(Default, Eq)]
pub struct NavigationProject {
    #[serde(default)]
    pub identity: String,
    pub name: String,
    pub url: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct NavigationSession {
    pub id: String,
    pub title: String,
    pub project_url: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct SessionScopeUiState {
    pub sessions: Vec<SessionSummary>,
    pub stages: Vec<StageSummary>,
    pub groups: Vec<StageGroup>,
    pub visible_count: usize,
}

#[vmux_api::ui_state_patch(Default)]
pub struct ChatUiStatePatch {
    pub session_directory: Option<SessionDirectorySelection>,
    pub snapshot: Option<Box<ChatSnapshot>>,
    pub composer: Option<ComposerContext>,
    pub composer_draft: Option<ChatComposerDraft>,
    pub mode: Option<ModeState>,
    pub model: Option<ModelState>,
    pub list_selection: Option<ChatListSelectionState>,
    pub composer_menu: Option<ChatComposerMenuState>,
    pub selector: Option<ChatSelectorState>,
    pub transcript: Option<Box<ChatTranscriptState>>,
    pub history_status: Option<ChatHistoryStatus>,
    pub viewport: Option<ChatViewportState>,
    pub attachments: Option<Box<ChatAttachments>>,
    pub media: Option<Box<ChatMediaState>>,
    pub composer_media: Option<Box<ChatComposerMedia>>,
    pub branches: Option<Box<ChatBranchesState>>,
    pub resume: Option<Box<ChatResumeState>>,
    pub composer_effect: Option<ChatComposerEffect>,
    pub prompt_focus: Option<ChatPromptFocusEffect>,
    pub mcp: Option<Box<McpServersUiState>>,
    pub mcp_scope: Option<SessionMcpScopeState>,
    pub live_view: Option<LiveViewState>,
}

#[vmux_api::ui_state(Default, patch = ChatUiStatePatch, version = 12)]
pub struct ChatUiState {
    pub session_directory: Option<SessionDirectorySelection>,
    pub snapshot: ChatSnapshot,
    pub snapshot_ready: bool,
    pub composer: ComposerContext,
    pub composer_draft: String,
    pub composer_ready: bool,
    pub mode: ModeState,
    pub model: ModelState,
    pub model_ready: bool,
    pub list_selection: Option<ChatListSelectionState>,
    pub composer_menu: ChatComposerMenuState,
    pub selector: ChatSelectorState,
    pub transcript: ChatTranscriptState,
    pub viewport: ChatViewportState,
    pub transcript_revision: u64,
    pub attachments: ChatAttachments,
    pub media: ChatMediaState,
    pub composer_media: ChatComposerMedia,
    pub branches: ChatBranchesState,
    pub resume: ChatResumeState,
    pub composer_effect: ChatComposerEffect,
    pub prompt_focus: Option<ChatPromptFocusEffect>,
    pub mcp: McpServersUiState,
    pub mcp_scope: SessionMcpScopeState,
    pub live_view: LiveViewState,
}

impl vmux_api::UiStateProjection<ChatUiStatePatch> for ChatUiState {
    fn apply(&mut self, patch: ChatUiStatePatch) {
        if let Some(session_directory) = patch.session_directory {
            self.session_directory = Some(session_directory);
        }
        if let Some(snapshot) = patch.snapshot {
            self.snapshot = *snapshot;
            self.snapshot_ready = true;
        }
        if let Some(composer) = patch.composer {
            self.composer = composer;
            self.composer_ready = true;
        }
        if let Some(composer_draft) = patch.composer_draft {
            self.composer_draft = composer_draft.text;
        }
        if let Some(mode) = patch.mode {
            self.mode = mode;
        }
        if let Some(model) = patch.model {
            self.model = model;
            self.model_ready = true;
        }
        if let Some(list_selection) = patch.list_selection {
            self.list_selection = Some(list_selection);
        }
        if let Some(composer_menu) = patch.composer_menu {
            self.composer_menu = composer_menu;
        }
        if let Some(selector) = patch.selector {
            self.selector = selector;
        }
        if let Some(transcript) = patch.transcript {
            self.transcript = *transcript;
            self.transcript_revision = self.transcript_revision.wrapping_add(1).max(1);
        }
        if let Some(viewport) = patch.viewport {
            self.viewport = viewport;
        }
        if let Some(history) = patch.history_status
            && self.viewport.session == history.session
        {
            self.transcript.has_older = history.has_older;
            self.transcript.loading = history.loading;
        }
        if let Some(attachments) = patch.attachments {
            self.attachments = *attachments;
        }
        if let Some(media) = patch.media {
            self.media = *media;
        }
        if let Some(composer_media) = patch.composer_media {
            self.composer_media = *composer_media;
        }
        if let Some(branches) = patch.branches {
            self.branches = *branches;
        }
        if let Some(resume) = patch.resume {
            self.resume = *resume;
        }
        if let Some(composer_effect) = patch.composer_effect {
            self.composer_effect = composer_effect;
        }
        if let Some(prompt_focus) = patch.prompt_focus {
            self.prompt_focus = Some(prompt_focus);
        }
        if let Some(mcp) = patch.mcp {
            self.mcp = *mcp;
        }
        if let Some(mcp_scope) = patch.mcp_scope {
            self.mcp_scope = mcp_scope;
        }
        if let Some(live_view) = patch.live_view {
            self.live_view = live_view;
        }
    }
}
