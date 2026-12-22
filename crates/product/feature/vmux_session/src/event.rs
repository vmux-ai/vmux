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
    SessionRepositories, SessionRepository, SessionRepositoryLookup, SessionsArchive,
    SessionsChooseDirectory, SessionsCleanup, SessionsCompare, SessionsCreate,
    SessionsDescriptionUpdate, SessionsOpen, SessionsRename, SessionsRestoreDeleted,
    SessionsStageChange,
};
pub use vmux_api::chat::{
    ChatBlock, ChatItem, ChatPlanStep, ChatSubagent, ChatTurn, WORKING_VERB_IDS,
};
pub use vmux_api::chat::{
    ResumableSessionEntry, ResumableSessions, ResumeListRequest, ResumeSession, SlashCommand,
    SlashCommandEntry, SlashCommands,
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

pub trait ChatViewportRange {
    fn item_limit(&self, total: usize) -> usize;
}

impl ChatViewportRange for ChatViewport {
    fn item_limit(&self, total: usize) -> usize {
        if self.following {
            return CHAT_INITIAL_ITEM_LIMIT as usize;
        }
        total
            .saturating_sub(self.loaded_start as usize)
            .max(CHAT_INITIAL_ITEM_LIMIT as usize)
    }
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
    pub authentication_methods: Vec<vmux_api::protocol::AuthenticationMethod>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_snapshot_rkyv_roundtrip() {
        let v = ChatSnapshot {
            status: "streaming".to_string(),
            conversation_title: "Refine generated summaries".to_string(),
            handoff_source: "Codex".to_string(),
            handoff_truncated: true,
            handoff_message_count: 2,
            choice_question: "Repository?".into(),
            choice_options: vec!["Local".into(), "Remote".into(), "Create".into()],
            queued: vec![
                QueuedPromptSnapshot {
                    id: 4,
                    text: "a".into(),
                    attachments: vec![ChatAttachment {
                        path: "/tmp/image.png".into(),
                        name: "image.png".into(),
                        mime_type: "image/png".into(),
                        size: 3,
                        preview_data_url: "data:image/png;base64,cG5n".into(),
                        media_url: String::new(),
                    }],
                },
                QueuedPromptSnapshot {
                    id: 9,
                    text: "b".into(),
                    attachments: Vec::new(),
                },
            ],
            paused: true,
            ..Default::default()
        };
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&v).unwrap();
        let back = rkyv::from_bytes::<ChatSnapshot, rkyv::rancor::Error>(&bytes).unwrap();
        assert_eq!(back.status, "streaming");
        assert_eq!(back.conversation_title, "Refine generated summaries");
        assert_eq!(back.queued.len(), 2);
        assert_eq!(back.queued[0].id, 4);
        assert_eq!(back.queued[0].text, "a");
        assert_eq!(back.queued[1].id, 9);
        assert_eq!(back.queued[1].text, "b");
        assert!(back.paused);
        assert_eq!(back.handoff_source, "Codex");
        assert!(back.handoff_truncated);
        assert_eq!(back.handoff_message_count, 2);
        assert_eq!(back.choice_question, "Repository?");
        assert_eq!(back.choice_options.len(), 3);
    }

    #[test]
    fn chat_transcript_state_rkyv_roundtrip() {
        let value = ChatTranscriptState {
            generation: 3,
            request_id: 7,
            prepend_revision: 2,
            items: vec![ChatItem::user("older")],
            loaded_start: 4,
            total: 92,
            loading: true,
            has_older: true,
            active_subagents: 2,
            active_tasks: 3,
        };
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&value).unwrap();
        let back = rkyv::from_bytes::<ChatTranscriptState, rkyv::rancor::Error>(&bytes).unwrap();
        assert_eq!((back.generation, back.request_id), (3, 7));
        assert_eq!((back.loaded_start, back.total), (4, 92));
        assert_eq!(back.prepend_revision, 2);
        assert!(back.loading);
        assert_eq!((back.active_subagents, back.active_tasks), (2, 3));
        assert_eq!(back.items, vec![ChatItem::user("older")]);
    }

    #[test]
    fn chat_media_entries_rkyv_roundtrip() {
        let value = ChatMediaEntries {
            request_id: 7,
            query: "Pictures/scr".into(),
            entries: vec![ChatMediaEntry {
                path: "/Users/me/Pictures/screenshot.png".into(),
                name: "screenshot.png".into(),
                parent: "~/Pictures".into(),
                mime_type: "image/png".into(),
                is_dir: false,
                preview_data_url: "data:image/png;base64,cG5n".into(),
            }],
        };
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&value).unwrap();
        let back = rkyv::from_bytes::<ChatMediaEntries, rkyv::rancor::Error>(&bytes).unwrap();
        assert_eq!(back.request_id, 7);
        assert_eq!(back.entries[0].name, "screenshot.png");
        assert!(
            back.entries[0]
                .preview_data_url
                .starts_with("data:image/png")
        );
    }

    #[test]
    fn chat_choice_selected_rkyv_roundtrip() {
        let value = ChatChoiceSelected { index: 2 };
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&value).unwrap();
        let back = rkyv::from_bytes::<ChatChoiceSelected, rkyv::rancor::Error>(&bytes).unwrap();

        assert_eq!(back.index, 2);
    }

    #[test]
    fn pending_approval_projects_nested_details_and_recovers_invalid_numbers() {
        let args = JsonValue::Object(vec![
            (
                "arguments".into(),
                JsonValue::Object(vec![(
                    "path".into(),
                    JsonValue::String("/tmp/SKILL.md".into()),
                )]),
            ),
            ("attempt".into(), JsonValue::Number("invalid".into())),
        ]);

        let approval = PendingApproval::new("call-1".into(), "read_file".into(), &args);

        assert_eq!(
            approval.details,
            vec![
                ApprovalDetail {
                    label: "Path".into(),
                    value: "/tmp/SKILL.md".into(),
                },
                ApprovalDetail {
                    label: "Attempt".into(),
                    value: "\"invalid\"".into(),
                },
            ]
        );
    }

    #[test]
    fn chat_item_turn_roundtrip() {
        let items = vec![
            ChatItem::User {
                event_id: String::new(),
                text: "hi".into(),
                context: Some("project policy".into()),
                attachments: vec![ChatAttachment {
                    path: "/tmp/image.png".into(),
                    name: "image.png".into(),
                    mime_type: "image/png".into(),
                    size: 3,
                    preview_data_url: "data:image/png;base64,cG5n".into(),
                    media_url: String::new(),
                }],
                created_at_ms: 100,
            },
            ChatItem::Turn(ChatTurn {
                blocks: vec![
                    ChatBlock::Thinking("hmm".into()),
                    ChatBlock::ToolResult {
                        call_id: "call-1".into(),
                        content: "ok".into(),
                        is_error: false,
                    },
                    ChatBlock::Text("done".into()),
                ],
                running: false,
                duration_secs: Some(12),
                step_count: 2,
                created_at_ms: 200,
                ..Default::default()
            }),
        ];
        let json = serde_json::to_string(&items).unwrap();
        let back: Vec<ChatItem> = serde_json::from_str(&json).unwrap();
        assert_eq!(back.len(), 2);
        assert!(matches!(
            &back[0],
            ChatItem::User { context, attachments, .. }
                if context.as_deref() == Some("project policy")
                    && attachments.first().is_some_and(|attachment| attachment.name == "image.png")
        ));
        let ChatItem::Turn(turn) = &back[1] else {
            panic!("expected turn")
        };
        assert_eq!(turn.step_count, 2);
        assert_eq!(turn.duration_secs, Some(12));
        assert_eq!(turn.blocks.len(), 3);
        assert!(matches!(
            turn.blocks[1],
            ChatBlock::ToolResult {
                is_error: false,
                ..
            }
        ));
    }

    #[test]
    fn working_verbs_nonempty() {
        assert!(!WORKING_VERB_IDS.is_empty());
    }

    #[test]
    fn resumable_sessions_rkyv_roundtrip() {
        let v = ResumableSessions {
            request_id: 8,
            query: "auth".into(),
            sessions: vec![ResumableSessionEntry {
                kind: "claude".into(),
                sid: "sid-9".into(),
                cwd: "/w".into(),
                title: "fix bug".into(),
                latest: "and the tests".into(),
                subtitle: "w".into(),
                age_seconds: 7200,
                updated_at: "2026-09-07".into(),
                agent_name: "Claude".into(),
                project: "w".into(),
                branch: "main".into(),
                cross_runtime: true,
                url: "vmux://sessions/claude/sid-9".into(),
                ..Default::default()
            }],
            offset: 0,
            total: 1,
        };
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&v).unwrap();
        let back = rkyv::from_bytes::<ResumableSessions, rkyv::rancor::Error>(&bytes).unwrap();
        assert_eq!(back.request_id, 8);
        assert_eq!(back.query, "auth");
        assert_eq!(back.sessions.len(), 1);
        assert_eq!(back.sessions[0].sid, "sid-9");
        assert_eq!(back.sessions[0].latest, "and the tests");
        assert_eq!(back.sessions[0].agent_name, "Claude");
        assert!(back.sessions[0].cross_runtime);
    }
}
