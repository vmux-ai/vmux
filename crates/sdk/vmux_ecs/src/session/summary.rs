use vmux_api::session::{AssistantBlock, Message};

use super::AgentConversationTitle;

#[vmux_api::contract(Default, Eq)]
pub struct CatalogSnapshot {
    pub stages: Vec<StageSummary>,
    pub sessions: Vec<SessionSummary>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProviderSession {
    pub kind: String,
    pub sid: String,
    pub agent: String,
    pub agent_name: String,
    pub name: String,
    pub description: String,
    pub cwd: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub conversation_title: String,
    pub last_prompt: String,
    pub archive: Option<ArchiveState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ArchiveState {
    Active(i64),
    Archived(i64),
}

impl ArchiveState {
    pub fn updated_at(self) -> i64 {
        match self {
            Self::Active(at) | Self::Archived(at) => at,
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct StageSummary {
    pub id: String,
    pub name: String,
    pub order: u32,
    pub terminal: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct SessionSummary {
    pub id: String,
    pub kind: String,
    pub sid: String,
    pub provider_kind: String,
    pub provider_sid: String,
    pub managed: bool,
    pub name: String,
    pub description: String,
    pub cwd: String,
    pub stage: String,
    pub created_at: i64,
    pub last_activated_at: i64,
    pub stage_changed_at: i64,
    pub archived_at: i64,
    pub agent: String,
    pub agent_name: String,
    pub agent_icon: String,
    pub agent_color: String,
    pub runtime: String,
    pub conversation_title: String,
    pub last_prompt: String,
    pub last_message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_summary: Option<vmux_api::session::PlanSummary>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionAge(pub u64);

impl SessionAge {
    pub const MINUTE: u64 = 60;
    pub const HOUR: u64 = 60 * Self::MINUTE;
    pub const DAY: u64 = 24 * Self::HOUR;
    pub const WEEK: u64 = 7 * Self::DAY;
    pub const MONTH: u64 = 30 * Self::DAY;
    pub const YEAR: u64 = 365 * Self::DAY;

    pub fn from_millis(timestamp: i64, now: i64) -> Self {
        if timestamp <= 0 {
            return Self(0);
        }
        Self(now.saturating_sub(timestamp).max(0) as u64 / 1_000)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionSummaryProjection {
    pub title: String,
    pub preview: String,
    pub age: SessionAge,
    pub terminal: bool,
    pub archived: bool,
    pub stale: bool,
}

impl SessionSummaryProjection {
    pub const STALE_AFTER: u64 = 3 * SessionAge::DAY;

    pub fn new(session: &SessionSummary, stages: &[StageSummary], now: i64) -> Self {
        let title = Self::title(session);
        let stage = Self::stage(session, stages);
        let terminal = stage.is_some_and(|stage| stage.terminal);
        let archived = session.archived_at > 0;
        let age = SessionAge::from_millis(session.last_activated_at, now);
        let stale = Self::stale(session, terminal, age);
        Self {
            preview: Self::preview(session, &title),
            title,
            age,
            terminal,
            archived,
            stale,
        }
    }

    pub fn is_stale(session: &SessionSummary, stages: &[StageSummary], now: i64) -> bool {
        let terminal = Self::stage(session, stages).is_some_and(|stage| stage.terminal);
        let age = SessionAge::from_millis(session.last_activated_at, now);
        Self::stale(session, terminal, age)
    }

    fn stage<'a>(session: &SessionSummary, stages: &'a [StageSummary]) -> Option<&'a StageSummary> {
        stages.iter().find(|stage| stage.id == session.stage)
    }

    fn stale(session: &SessionSummary, terminal: bool, age: SessionAge) -> bool {
        let active = matches!(
            session.runtime.as_str(),
            "streaming" | "awaiting" | "installing" | "errored"
        );
        !terminal && !active && age.0 >= Self::STALE_AFTER
    }

    pub fn matches(session: &SessionSummary, query: &str) -> bool {
        query.is_empty()
            || session.name.to_ascii_lowercase().contains(query)
            || session.description.to_ascii_lowercase().contains(query)
            || session.cwd.to_ascii_lowercase().contains(query)
            || session.agent.to_ascii_lowercase().contains(query)
            || session.agent_name.to_ascii_lowercase().contains(query)
            || session
                .conversation_title
                .to_ascii_lowercase()
                .contains(query)
            || session.last_prompt.to_ascii_lowercase().contains(query)
            || session.last_message.to_ascii_lowercase().contains(query)
    }

    fn title(session: &SessionSummary) -> String {
        for title in [
            &session.conversation_title,
            &session.name,
            &session.last_prompt,
            &session.sid,
        ] {
            if !title.trim().is_empty() {
                return title.clone();
            }
        }
        String::new()
    }

    fn preview(session: &SessionSummary, title: &str) -> String {
        for preview in [
            &session.last_prompt,
            &session.last_message,
            &session.description,
        ] {
            if !preview.trim().is_empty() && preview != title {
                return preview.clone();
            }
        }
        String::new()
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct ConversationPreview {
    pub title: String,
    pub last_prompt: String,
    pub last_message: String,
}

impl ConversationPreview {
    pub fn from(title: Option<&AgentConversationTitle>, messages: &[Message]) -> Self {
        let title = title
            .map(|title| Self::compact(&title.0))
            .unwrap_or_default();
        let last_prompt = messages
            .iter()
            .rev()
            .find_map(Self::prompt)
            .unwrap_or_default();
        let last_message = messages
            .iter()
            .rev()
            .find_map(Self::message)
            .unwrap_or_default();
        Self {
            title,
            last_prompt,
            last_message,
        }
    }

    fn prompt(message: &Message) -> Option<String> {
        let Message::User { text, .. } = message else {
            return None;
        };
        let text = Self::compact(text);
        (!text.is_empty()).then_some(text)
    }

    fn message(message: &Message) -> Option<String> {
        let text = match message {
            Message::User { text, .. } => text,
            Message::Assistant { blocks } => blocks.iter().rev().find_map(|block| match block {
                AssistantBlock::Text(text) => Some(text),
                _ => None,
            })?,
            Message::ToolResult { .. } => return None,
        };
        let text = Self::compact(text);
        (!text.is_empty()).then_some(text)
    }

    fn compact(value: &str) -> String {
        let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.chars().count() <= 160 {
            return normalized;
        }
        let mut compact = normalized.chars().take(159).collect::<String>();
        compact.push('…');
        compact
    }
}

#[vmux_api::contract(Eq)]
pub enum SessionFilter {
    Current,
    Stage(String),
    Archived,
    Agent(String),
    Project(String),
    Updated(UpdatedFilter),
}

#[vmux_api::contract(Eq)]
pub struct SessionFilterPresentation {
    pub label: String,
    pub dot: String,
}

#[vmux_api::contract(Copy, Eq)]
pub enum UpdatedComparison {
    Before,
    OnOrBefore,
    After,
    OnOrAfter,
    Within,
}

#[vmux_api::contract(Eq)]
#[derive(bevy_ecs::prelude::Component)]
pub struct UpdatedFilter {
    pub comparison: UpdatedComparison,
    pub threshold: i64,
    pub value_label: String,
}

#[vmux_api::contract(Eq)]
pub struct StageGroup {
    pub stage: StageSummary,
    pub sessions: Vec<SessionSummary>,
}

impl StageGroup {
    pub fn dot(id: &str) -> &'static str {
        match id {
            "in_progress" => "bg-warning",
            "stale" => "bg-muted-foreground/55",
            "in_review" => "bg-violet-400",
            "done" => "bg-success",
            "canceled" => "bg-muted-foreground/45",
            _ => "bg-primary/75",
        }
    }
}
