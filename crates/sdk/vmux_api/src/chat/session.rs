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
        #[serde(default, skip_serializing_if = "ChatItem::IS_ZERO")]
        created_at_ms: u64,
    },
    Turn(ChatTurn),
}

impl ChatItem {
    const IS_ZERO: fn(&u64) -> bool = |value| *value == 0;
}

impl From<&ChatItem> for Vec<String> {
    fn from(item: &ChatItem) -> Self {
        match item {
            ChatItem::User { event_id, .. } if !event_id.is_empty() => vec![event_id.clone()],
            ChatItem::Turn(turn) => {
                let mut ids = Self::new();
                for id in &turn.block_ids {
                    if !id.is_empty() {
                        ids.push(id.clone());
                    }
                }
                ids
            }
            _ => Self::new(),
        }
    }
}

impl From<String> for ChatItem {
    fn from(text: String) -> Self {
        Self::User {
            event_id: String::new(),
            text,
            context: None,
            attachments: Vec::new(),
            created_at_ms: 0,
        }
    }
}

impl From<&str> for ChatItem {
    fn from(text: &str) -> Self {
        Self::from(text.to_string())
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
    #[serde(default, skip_serializing_if = "ChatItem::IS_ZERO")]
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
}

impl From<SlashCommand> for &'static str {
    fn from(command: SlashCommand) -> Self {
        match command {
            SlashCommand::Upload => "upload",
            SlashCommand::Resume => "resume",
            SlashCommand::Mcp => "connectors",
            SlashCommand::Model => "model",
        }
    }
}

impl AsRef<str> for SlashCommand {
    fn as_ref(&self) -> &str {
        <&'static str>::from(*self)
    }
}

impl<F> From<(bool, F)> for SlashCommands
where
    F: FnMut(&str) -> String,
{
    fn from((include_model, mut translate): (bool, F)) -> Self {
        let mut commands =
            Vec::with_capacity(SlashCommand::DEFAULTS.len() + usize::from(include_model));
        for &command in SlashCommand::DEFAULTS {
            let description_key = match command {
                SlashCommand::Upload => "slash-command-upload-description",
                SlashCommand::Resume => "slash-command-resume-description",
                SlashCommand::Mcp => "connectors-command-description",
                SlashCommand::Model => "slash-command-model-description",
            };
            commands.push(SlashCommandEntry {
                command,
                description: translate(description_key),
                delegated: matches!(command, SlashCommand::Resume | SlashCommand::Mcp),
            });
        }
        if include_model {
            commands.push(SlashCommandEntry {
                command: SlashCommand::Model,
                description: translate("slash-command-model-description"),
                delegated: false,
            });
        }
        Self { commands }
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
