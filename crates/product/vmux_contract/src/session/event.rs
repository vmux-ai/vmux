use vmux_api::protocol::AuthenticationMethod;

pub use composer::{
    ChatApproval, ChatBranchesRequest, ChatBranchesState, ChatCancel, ChatCancelQueuedPrompt,
    ChatChoiceSelected, ChatClearQueue, ChatComposerDraft, ChatComposerEffect, ChatComposerMedia,
    ChatComposerMenuKind, ChatComposerMenuRequest, ChatComposerMenuState,
    ChatDismissSelectorRequest, ChatDraftChanged, ChatEscape, ChatGoToBranch,
    ChatHistoryMoreRequest, ChatHistoryStatus, ChatListChooseRequest, ChatListKind,
    ChatListSelectionChanged, ChatListSelectionState, ChatMediaQueryRequest, ChatMediaState,
    ChatPromptFocusEffect, ChatRemoveAttachment, ChatResume, ChatResumeQueryRequest,
    ChatResumeState, ChatRetrySession, ChatSelectWorkspace, ChatSelectorState,
    ChatSlashCommandRequest, ChatStop, ChatSubmit, ChatToolFileOpen, ChatTranscriptState,
    ComposerContext, LiveViewState, ModeState, ModelState, SelectMode, SelectModel,
    SessionMcpScopeState, SetAgentEffort, SetLiveViewPolicy, ToggleSessionMcpServer,
};
pub use manager::{
    ManagerCategorySelected, ManagerDateFilterAdded, ManagerFilterAdded, ManagerFilterRemoved,
    ManagerModeChanged, ManagerQueryChanged, ManagerSelectionChanged, ManagerSelectionCleared,
    ManagerWithinFilterAdded, ProviderSessionTarget, SessionDirectorySelection,
    SessionRepositories, SessionRepository, SessionsArchive, SessionsChooseDirectory,
    SessionsCleanup, SessionsCompare, SessionsCreate, SessionsDescriptionUpdate, SessionsOpen,
    SessionsRename, SessionsRestoreDeleted, SessionsStageChange,
};
pub use vmux_api::chat::{
    ChatBlock, ChatItem, ChatPlanStep, ChatSubagent, ChatTurn, ResumableSessionEntry,
    ResumableSessions, ResumeListRequest, ResumeSession, SlashCommand, SlashCommandEntry,
    SlashCommands, WORKING_VERB_IDS,
};
use vmux_api::json::JsonValue;
pub use vmux_api::prompt_media::{
    ChatAttachPaths, ChatAttachment, ChatAttachments, ChatMediaEntries, ChatMediaEntry,
    ChatMediaListRequest, ChatPasteMedia, ChatPickFiles,
};
pub use vmux_api::protocol::ApprovalDecision;
pub use vmux_api::session::ModelOptionEntry;

pub use vmux_ecs::event::ProjectBranch as ChatBranch;

mod composer;
mod manager;

pub const CHAT_INITIAL_ITEM_LIMIT: u32 = 48;
pub const CHAT_HISTORY_PAGE_SIZE: u32 = 40;
pub const CHAT_HISTORY_MAX_PAGE_SIZE: u32 = 80;

#[vmux_api::contract(Copy, Eq, Default)]
#[derive(bevy_ecs::prelude::Component)]
pub struct ChatViewport {
    pub top: i32,
    pub loaded_start: u32,
    pub following: bool,
}

#[vmux_api::ui_event]
pub struct ChatViewportChanged {
    pub session: String,
    pub viewport: ChatViewport,
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatViewportState {
    pub session: String,
    pub position: Option<ChatViewport>,
}

#[vmux_api::contract(Default, Eq)]
pub struct QueuedPromptSnapshot {
    pub id: u64,
    pub text: String,
    pub attachments: Vec<ChatAttachment>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatSnapshot {
    #[serde(default)]
    pub setup_pending: bool,
    pub authentication_methods: Vec<AuthenticationMethod>,
    pub authentication_pending: bool,
    pub install_percent: Option<u8>,
    pub status: String,
    pub error: String,
    pub header_name: String,
    pub page_title: String,
    pub accent_rgb: String,
    pub installing: bool,
    pub installing_splash: bool,
    pub streaming: bool,
    pub choice_pending: bool,
    pub approval: Option<PendingApproval>,
    pub queued: Vec<QueuedPromptSnapshot>,
    pub paused: bool,
    #[serde(default)]
    pub agent_id: String,
    pub agent_name: String,
    pub conversation_title: String,
    pub transcript_loading: bool,
    pub agent_icon: String,
    pub accent_color: String,
    #[serde(default)]
    pub user_name: String,
    #[serde(default)]
    pub user_initials: String,
    #[serde(default)]
    pub user_color: String,
    pub handoff_source: String,
    pub handoff_truncated: bool,
    pub handoff_message_count: u32,
    pub choice_question: String,
    pub choice_options: Vec<String>,
}

#[vmux_api::contract(Eq)]
pub struct PendingApproval {
    pub call_id: String,
    pub name: String,
    pub details: Vec<ApprovalDetail>,
}

impl PendingApproval {
    pub fn new(call_id: String, name: String, args: &JsonValue) -> Self {
        Self {
            call_id,
            name,
            details: ApprovalDetail::rows(args),
        }
    }
}

#[vmux_api::contract(Eq)]
pub struct ApprovalDetail {
    pub label: String,
    pub value: String,
}

impl ApprovalDetail {
    fn rows(value: &JsonValue) -> Vec<Self> {
        let mut details = Vec::new();
        Self::flatten("", value, &mut details);
        details
    }

    fn flatten(path: &str, value: &JsonValue, details: &mut Vec<Self>) {
        if let JsonValue::Object(fields) = value {
            for (name, value) in fields {
                let child_path = if path.is_empty() {
                    name.clone()
                } else {
                    format!("{path}.{name}")
                };
                Self::flatten(&child_path, value, details);
            }
            return;
        }
        let value = match value {
            JsonValue::String(value) => value.clone(),
            other => serde_json::to_string_pretty(&Self::readable(other)).unwrap_or_default(),
        };
        details.push(Self {
            label: Self::label(path),
            value,
        });
    }

    fn readable(value: &JsonValue) -> serde_json::Value {
        match value {
            JsonValue::Null => serde_json::Value::Null,
            JsonValue::Bool(value) => serde_json::Value::Bool(*value),
            JsonValue::Number(value) => serde_json::from_str(value)
                .unwrap_or_else(|_| serde_json::Value::String(value.clone())),
            JsonValue::String(value) => serde_json::Value::String(value.clone()),
            JsonValue::Array(values) => {
                serde_json::Value::Array(values.iter().map(Self::readable).collect())
            }
            JsonValue::Object(fields) => {
                let mut object = serde_json::Map::new();
                for (name, value) in fields {
                    object.insert(name.clone(), Self::readable(value));
                }
                serde_json::Value::Object(object)
            }
        }
    }

    fn label(path: &str) -> String {
        let path = path.strip_prefix("arguments.").unwrap_or(path);
        let label = if path.is_empty() { "details" } else { path };
        label
            .split('.')
            .map(|part| {
                let words = part.replace('_', " ");
                let mut chars = words.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }
}
