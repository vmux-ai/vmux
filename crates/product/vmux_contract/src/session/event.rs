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

pub use crate::event::ProjectBranch as ChatBranch;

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

impl From<(String, String, &JsonValue)> for PendingApproval {
    fn from((call_id, name, args): (String, String, &JsonValue)) -> Self {
        let mut details = Vec::new();
        let mut stack = vec![(String::new(), args)];
        while let Some((path, value)) = stack.pop() {
            if let JsonValue::Object(fields) = value {
                for (field, child) in fields.iter().rev() {
                    let child_path = if path.is_empty() {
                        field.clone()
                    } else {
                        format!("{path}.{field}")
                    };
                    stack.push((child_path, child));
                }
                continue;
            }
            let rendered = match value {
                JsonValue::String(text) => text.clone(),
                other => {
                    let readable = match serde_json::Value::try_from(other) {
                        Ok(parsed) => parsed,
                        Err(_) => {
                            let mut work = vec![(false, other)];
                            let mut values = Vec::<serde_json::Value>::new();
                            while let Some((expanded, node)) = work.pop() {
                                match node {
                                    JsonValue::Null => values.push(serde_json::Value::Null),
                                    JsonValue::Bool(v) => values.push(serde_json::Value::Bool(*v)),
                                    JsonValue::Number(v) => {
                                        values.push(serde_json::from_str(v).unwrap_or_else(|_| {
                                            serde_json::Value::String(v.clone())
                                        }))
                                    }
                                    JsonValue::String(v) => {
                                        values.push(serde_json::Value::String(v.clone()))
                                    }
                                    JsonValue::Array(items) if !expanded => {
                                        work.push((true, node));
                                        for item in items.iter().rev() {
                                            work.push((false, item));
                                        }
                                    }
                                    JsonValue::Array(items) => {
                                        let start = values.len().saturating_sub(items.len());
                                        let array = values.drain(start..).collect();
                                        values.push(serde_json::Value::Array(array));
                                    }
                                    JsonValue::Object(fields) if !expanded => {
                                        work.push((true, node));
                                        for (_, child) in fields.iter().rev() {
                                            work.push((false, child));
                                        }
                                    }
                                    JsonValue::Object(fields) => {
                                        let start = values.len().saturating_sub(fields.len());
                                        let mut object = serde_json::Map::new();
                                        for ((key, _), val) in
                                            fields.iter().zip(values.drain(start..))
                                        {
                                            object.insert(key.clone(), val);
                                        }
                                        values.push(serde_json::Value::Object(object));
                                    }
                                }
                            }
                            values.pop().unwrap_or(serde_json::Value::Null)
                        }
                    };
                    serde_json::to_string_pretty(&readable).unwrap_or_default()
                }
            };
            let trimmed = path.strip_prefix("arguments.").unwrap_or(&path);
            let label = if trimmed.is_empty() {
                "Details".to_string()
            } else {
                trimmed
                    .split('.')
                    .map(|part| {
                        let words = part.replace('_', " ");
                        let mut chars = words.chars();
                        match chars.next() {
                            Some(first) => {
                                first.to_uppercase().collect::<String>() + chars.as_str()
                            }
                            None => String::new(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" · ")
            };
            details.push(ApprovalDetail {
                label,
                value: rendered,
            });
        }
        Self {
            call_id,
            name,
            details,
        }
    }
}

#[vmux_api::contract(Eq)]
pub struct ApprovalDetail {
    pub label: String,
    pub value: String,
}
