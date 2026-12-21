use crate::prompt_media::ChatAttachment;

use super::{ChatActivityKind, ChatBlock, ChatTurnRow};

#[vmux_api::contract(Eq)]
pub enum ChatItem {
    User {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        event_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<ChatAttachment>,
        #[serde(default, skip_serializing_if = "ChatItem::is_zero")]
        created_at_ms: u64,
    },
    Turn(ChatTurn),
}

impl ChatItem {
    fn is_zero(value: &u64) -> bool {
        *value == 0
    }

    pub fn identity_keys(&self) -> Vec<String> {
        match self {
            Self::User { event_id, .. } if !event_id.is_empty() => vec![event_id.clone()],
            Self::Turn(turn) => {
                let mut ids = Vec::new();
                for id in &turn.block_ids {
                    if !id.is_empty() {
                        ids.push(id.clone());
                    }
                }
                ids
            }
            _ => Vec::new(),
        }
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self::User {
            event_id: String::new(),
            text: text.into(),
            context: None,
            attachments: Vec::new(),
            created_at_ms: 0,
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatTurn {
    pub blocks: Vec<ChatBlock>,
    #[serde(default)]
    pub block_ids: Vec<String>,
    #[serde(default)]
    pub rows: Vec<ChatTurnRow>,
    #[serde(default)]
    pub copy_text: String,
    #[serde(default)]
    pub activity: ChatActivityKind,
    #[serde(default)]
    pub active_subagents: u32,
    #[serde(default)]
    pub active_tasks: u32,
    pub running: bool,
    pub duration_secs: Option<u32>,
    pub step_count: u32,
    #[serde(default, skip_serializing_if = "ChatItem::is_zero")]
    pub created_at_ms: u64,
}

impl ChatTurn {
    pub const WORKING_VERB_IDS: &'static [&'static str] = WORKING_VERB_IDS;
}

pub const WORKING_VERB_IDS: &[&str] = &[
    "agent-working-working",
    "agent-working-thinking",
    "agent-working-pondering",
    "agent-working-noodling",
    "agent-working-percolating",
    "agent-working-conjuring",
    "agent-working-cooking",
    "agent-working-brewing",
    "agent-working-musing",
    "agent-working-ruminating",
    "agent-working-scheming",
    "agent-working-synthesizing",
    "agent-working-tinkering",
    "agent-working-churning",
    "agent-working-vibing",
    "agent-working-simmering",
    "agent-working-crafting",
    "agent-working-divining",
    "agent-working-mulling",
    "agent-working-spelunking",
];

#[vmux_api::ui_event(Default, Eq)]
pub struct PromptHistoryRequest {
    pub agent: String,
    pub cwd: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct PromptHistory {
    pub prompts: Vec<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ResumableSessionEntry {
    pub kind: String,
    pub sid: String,
    pub cwd: String,
    pub url: String,
    pub title: String,
    pub latest: String,
    pub subtitle: String,
    pub age_seconds: u64,
    #[serde(default)]
    pub updated_at: String,
    pub agent_name: String,
    pub project: String,
    pub branch: String,
    pub cross_runtime: bool,
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub stage_name: String,
    #[serde(default)]
    pub stage_order: u32,
    #[serde(default)]
    pub runtime: String,
    #[serde(default)]
    pub terminal: bool,
    #[serde(default)]
    pub stale: bool,
}

#[vmux_api::contract(Default)]
pub struct ResumableSessions {
    pub request_id: u64,
    pub query: String,
    pub sessions: Vec<ResumableSessionEntry>,
    pub offset: u32,
    pub total: u32,
}

impl ResumableSessions {
    pub const PAGE: u32 = 50;
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum SlashCommand {
    #[default]
    Upload,
    Resume,
    Mcp,
    Model,
}

impl SlashCommand {
    pub const DEFAULTS: &'static [Self] = &[Self::Upload, Self::Resume, Self::Mcp];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Upload => "upload",
            Self::Resume => "resume",
            Self::Mcp => "connectors",
            Self::Model => "model",
        }
    }

    pub const fn description_key(self) -> &'static str {
        match self {
            Self::Upload => "slash-command-upload-description",
            Self::Resume => "slash-command-resume-description",
            Self::Mcp => "connectors-command-description",
            Self::Model => "slash-command-model-description",
        }
    }

    pub const fn delegated(self) -> bool {
        matches!(self, Self::Resume | Self::Mcp)
    }

    pub fn entries(
        include_model: bool,
        mut translate: impl FnMut(&str) -> String,
    ) -> Vec<SlashCommandEntry> {
        let mut entries = Vec::with_capacity(Self::DEFAULTS.len() + usize::from(include_model));
        for &command in Self::DEFAULTS {
            entries.push(SlashCommandEntry {
                command,
                description: translate(command.description_key()),
                delegated: command.delegated(),
            });
        }
        if include_model {
            entries.push(SlashCommandEntry {
                command: Self::Model,
                description: translate(Self::Model.description_key()),
                delegated: Self::Model.delegated(),
            });
        }
        entries
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct SlashCommandEntry {
    pub command: SlashCommand,
    pub description: String,
    pub delegated: bool,
}

#[vmux_api::contract(Default)]
pub struct SlashCommands {
    pub commands: Vec<SlashCommandEntry>,
}

#[vmux_api::ui_event(Default)]
pub struct ResumeListRequest {
    pub request_id: u64,
    pub query: String,
    pub offset: u32,
}

#[vmux_api::ui_event(Default)]
pub struct ResumeSession {
    pub kind: String,
    pub sid: String,
    pub cwd: String,
    pub open: Option<crate::open_target::OpenTarget>,
}
