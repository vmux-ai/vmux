use super::{ChatToolCall, ChatToolChild};

#[vmux_api::contract(Eq)]
pub enum ChatBlock {
    Text(String),
    Thinking(String),
    ToolUse {
        call_id: String,
        name: String,
        args: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<crate::session::ToolKind>,
        parent_call_id: Option<String>,
    },
    Subagent(Box<ChatSubagent>),
    Diff {
        call_id: String,
        path: String,
        old_text: Option<String>,
        new_text: String,
    },
    Plan {
        steps: Vec<ChatPlanStep>,
    },
    ToolResult {
        call_id: String,
        content: String,
        is_error: bool,
    },
    Reconnect {
        attempt: u32,
        total: u32,
    },
}

#[vmux_api::contract(Eq)]
pub struct ChatSubagent {
    pub call_id: String,
    pub provider: String,
    pub title: String,
    pub status: String,
    pub activity: String,
    pub agent_name: Option<String>,
    pub thread_id: Option<String>,
    pub parent_thread_id: Option<String>,
    pub child_thread_ids: Vec<String>,
    pub parent_call_id: Option<String>,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub raw_input: String,
}

#[vmux_api::contract(Eq)]
pub struct ChatPlanStep {
    pub content: String,
    pub status: String,
}

#[vmux_api::contract(Eq)]
pub enum ChatTurnRow {
    Text {
        index: u32,
        text: String,
    },
    Thinking {
        index: u32,
        text: String,
        latest: bool,
    },
    Tool(ChatToolCall),
    FinishedTools {
        index: u32,
        calls: Vec<ChatToolCall>,
    },
    Subagent(ChatSubagentState),
    Plan {
        index: u32,
        steps: Vec<ChatPlanItem>,
    },
    Diff(ChatDiff),
    ToolResult {
        index: u32,
        content: String,
        is_error: bool,
    },
    Reconnect {
        index: u32,
        attempt: u32,
        total: u32,
    },
}

impl ChatTurnRow {
    pub fn index(&self) -> u32 {
        match self {
            Self::Text { index, .. }
            | Self::Thinking { index, .. }
            | Self::FinishedTools { index, .. }
            | Self::Plan { index, .. }
            | Self::ToolResult { index, .. }
            | Self::Reconnect { index, .. } => *index,
            Self::Tool(call) => call.index,
            Self::Subagent(subagent) => subagent.index,
            Self::Diff(diff) => diff.index,
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatSubagentState {
    pub index: u32,
    pub call_id: String,
    pub provider: String,
    pub title: String,
    pub status: ChatSubagentStatus,
    pub activity: String,
    pub agent_name: Option<String>,
    pub thread_id: Option<String>,
    pub parent_thread_id: Option<String>,
    pub child_threads: String,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub raw_input: String,
    pub children: Vec<ChatToolChild>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatSubagentSummary {
    pub index: u32,
    pub title: String,
    pub status: ChatSubagentStatus,
    pub provider: String,
    pub agent_name: Option<String>,
    pub prompt: Option<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatDiff {
    pub index: u32,
    pub path: String,
    pub name: String,
    pub lines: Vec<ChatDiffLine>,
}

#[vmux_api::contract(Eq)]
pub struct ChatDiffLine {
    pub kind: ChatDiffLineKind,
    pub text: String,
}

#[vmux_api::contract(Copy, Eq)]
pub enum ChatDiffLineKind {
    Removed,
    Added,
}

#[vmux_api::contract(Eq)]
pub struct ChatPlanItem {
    pub content: String,
    pub status: ChatPlanStatus,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum ChatPlanStatus {
    Complete,
    Active,
    #[default]
    Pending,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum ChatSubagentStatus {
    Running,
    Complete,
    Failed,
    #[default]
    Pending,
}

#[vmux_api::contract(Default, Eq)]
pub enum ChatActivityKind {
    #[default]
    None,
    Thinking,
    Writing,
    Installing,
    Awaiting,
    Language(String),
    ReadFile,
    WriteFile,
    Layout,
    Worktree,
    Search,
    Image,
    Screenshot,
    OpenPage,
    Command,
    Browser,
    Guardian,
    Subagent,
    Tool,
    Output,
    Error,
    Plan,
    Diff,
    Reconnect,
}
