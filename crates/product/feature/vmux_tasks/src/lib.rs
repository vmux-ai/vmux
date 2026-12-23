#[cfg(feature = "host")]
pub use host::TasksPagePlugin;
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("vmux.ron");

    fn cache() -> &'static std::sync::OnceLock<vmux_feature::manifest::FeatureManifest> {
        static CACHE: std::sync::OnceLock<vmux_feature::manifest::FeatureManifest> =
            std::sync::OnceLock::new();
        &CACHE
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub enum TaskStatus {
    #[default]
    Backlog,
    InProgress,
    InReview,
    Done,
}

impl TaskStatus {
    pub const ALL: [Self; 4] = [Self::Backlog, Self::InProgress, Self::InReview, Self::Done];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Backlog => "backlog",
            Self::InProgress => "in_progress",
            Self::InReview => "in_review",
            Self::Done => "done",
        }
    }

    pub const fn label_id(self) -> &'static str {
        match self {
            Self::Backlog => "tasks-status-backlog",
            Self::InProgress => "tasks-status-in-progress",
            Self::InReview => "tasks-status-in-review",
            Self::Done => "tasks-status-done",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Backlog => Self::InProgress,
            Self::InProgress => Self::InReview,
            Self::InReview => Self::Done,
            Self::Done => Self::Backlog,
        }
    }
}

impl TryFrom<&str> for TaskStatus {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value.trim().to_ascii_lowercase().as_str() {
            "backlog" | "todo" | "to do" => Ok(Self::Backlog),
            "in_progress" | "in progress" | "started" => Ok(Self::InProgress),
            "in_review" | "in review" | "review" => Ok(Self::InReview),
            "done" | "completed" => Ok(Self::Done),
            _ => Err(()),
        }
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub enum TaskPriority {
    Urgent,
    High,
    #[default]
    Medium,
    Low,
}

impl TaskPriority {
    pub const ALL: [Self; 4] = [Self::Urgent, Self::High, Self::Medium, Self::Low];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Urgent => "urgent",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }

    pub const fn label_id(self) -> &'static str {
        match self {
            Self::Urgent => "tasks-priority-urgent",
            Self::High => "tasks-priority-high",
            Self::Medium => "tasks-priority-medium",
            Self::Low => "tasks-priority-low",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Low => Self::Medium,
            Self::Medium => Self::High,
            Self::High => Self::Urgent,
            Self::Urgent => Self::Low,
        }
    }
}

impl TryFrom<&str> for TaskPriority {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value.trim().to_ascii_lowercase().as_str() {
            "urgent" | "p0" | "p1" => Ok(Self::Urgent),
            "high" | "p2" => Ok(Self::High),
            "medium" | "p3" => Ok(Self::Medium),
            "low" | "p4" => Ok(Self::Low),
            _ => Err(()),
        }
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub enum TaskViewMode {
    #[default]
    Kanban,
    List,
    Cycle,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub enum PrCheckState {
    #[default]
    None,
    Pending,
    Passing,
    Failing,
}

impl TryFrom<&str> for PrCheckState {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pending" | "running" => Ok(Self::Pending),
            "passing" | "success" | "passed" => Ok(Self::Passing),
            "failing" | "failed" | "failure" => Ok(Self::Failing),
            "" | "none" => Ok(Self::None),
            _ => Err(()),
        }
    }
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct TaskItem {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    pub cycle: String,
    pub labels: Vec<String>,
    pub description: String,
    pub branch: String,
    pub worktree: String,
    pub session_id: String,
    pub session_status: String,
    pub pr_url: String,
    pub pr_checks: PrCheckState,
    pub external_id: String,
}

impl From<&TaskItem> for String {
    fn from(task: &TaskItem) -> Self {
        let checks = match task.pr_checks {
            PrCheckState::None => "",
            PrCheckState::Pending => "pending",
            PrCheckState::Passing => "passing",
            PrCheckState::Failing => "failing",
        };
        let labels = task
            .labels
            .iter()
            .map(|label| SingleLineField(label).clean())
            .collect::<Vec<_>>()
            .join(", ");
        let mut out = format!(
            "---\nid: {}\ntitle: {}\nstatus: {}\npriority: {}\ncycle: {}\nlabels: [{}]\n",
            SingleLineField(&task.id).clean(),
            SingleLineField(&task.title).clean(),
            task.status.key(),
            task.priority.key(),
            SingleLineField(&task.cycle).clean(),
            labels,
        );
        if !task.branch.is_empty() {
            out.push_str(&format!(
                "branch: {}\n",
                SingleLineField(&task.branch).clean()
            ));
        }
        if !task.worktree.is_empty() {
            out.push_str(&format!(
                "worktree: {}\n",
                SingleLineField(&task.worktree).clean()
            ));
        }
        if !task.session_id.is_empty() {
            out.push_str(&format!(
                "session_id: {}\n",
                SingleLineField(&task.session_id).clean()
            ));
        }
        if !task.pr_url.is_empty() {
            out.push_str(&format!(
                "pr_url: {}\n",
                SingleLineField(&task.pr_url).clean()
            ));
        }
        if !checks.is_empty() {
            out.push_str(&format!("pr_checks: {checks}\n"));
        }
        if !task.external_id.is_empty() {
            out.push_str(&format!(
                "external_id: {}\n",
                SingleLineField(&task.external_id).clean()
            ));
        }
        out.push_str("---\n\n");
        out.push_str(task.description.trim());
        out.push('\n');
        out
    }
}

struct SingleLineField<'a>(&'a str);

impl SingleLineField<'_> {
    fn clean(&self) -> String {
        self.0.replace(['\r', '\n'], " ")
    }
}

impl TryFrom<(&str, &str)> for TaskItem {
    type Error = ();

    fn try_from((fallback_id, raw): (&str, &str)) -> Result<Self, Self::Error> {
        let mut task = Self {
            id: fallback_id.to_string(),
            title: fallback_id.to_string(),
            ..Default::default()
        };
        let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
        let trimmed = normalized.trim_start();
        if let Some(rest) = trimmed.strip_prefix("---\n")
            && let Some((front, body)) = rest.split_once("\n---")
        {
            for line in front.lines() {
                let Some((k, v)) = line.split_once(':') else {
                    continue;
                };
                let val = v.trim().trim_matches('"');
                match k.trim() {
                    "id" if !val.is_empty()
                        && val.len() <= 128
                        && val.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
                        }) =>
                    {
                        task.id = val.to_string()
                    }
                    "title" if !val.is_empty() => task.title = val.to_string(),
                    "status" => {
                        if let Ok(status) = TaskStatus::try_from(val) {
                            task.status = status;
                        }
                    }
                    "priority" => {
                        if let Ok(priority) = TaskPriority::try_from(val) {
                            task.priority = priority;
                        }
                    }
                    "cycle" => task.cycle = val.to_string(),
                    "labels" => {
                        let inner = val.trim_start_matches('[').trim_end_matches(']');
                        task.labels = inner
                            .split(',')
                            .map(|item| item.trim().trim_matches('"').to_string())
                            .filter(|item| !item.is_empty())
                            .collect();
                    }
                    "branch" => task.branch = val.to_string(),
                    "worktree" => task.worktree = val.to_string(),
                    "session_id" => task.session_id = val.to_string(),
                    "pr_url" => task.pr_url = val.to_string(),
                    "pr_checks" => {
                        if let Ok(checks) = PrCheckState::try_from(val) {
                            task.pr_checks = checks;
                        }
                    }
                    "external_id" => task.external_id = val.to_string(),
                    _ => {}
                }
            }
            task.description = body.trim().to_string();
        } else {
            task.description = raw.trim().to_string();
        }
        if task.id.is_empty()
            || task.id.len() > 128
            || !task
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(());
        }
        Ok(task)
    }
}

#[derive(
    Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Archive, RkyvSerialize, RkyvDeserialize,
)]
pub struct TaskFormState {
    pub open: bool,
    pub title: String,
    pub description: String,
    pub priority: TaskPriority,
    pub cycle: String,
}

impl Default for TaskFormState {
    fn default() -> Self {
        Self {
            open: false,
            title: String::new(),
            description: String::new(),
            priority: TaskPriority::Medium,
            cycle: "Sprint 1".to_string(),
        }
    }
}

#[vmux_api::ui_state(Default)]
pub struct TasksUiState {
    pub address: vmux_api::address::PageAddress,
    pub root_path: String,
    pub view_mode: TaskViewMode,
    pub active_cycle: Option<String>,
    pub cycles: Vec<String>,
    pub selected_id: Option<String>,
    pub tasks: Vec<TaskItem>,
    pub form: TaskFormState,
    pub error: Option<String>,
}

#[vmux_api::ui_event(Default)]
pub struct TasksRefreshRequest {
    pub root: Option<String>,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct TasksViewModeRequest {
    pub mode: TaskViewMode,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct TasksSelectRequest {
    pub task_id: Option<String>,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct TasksFilterCycleRequest {
    pub cycle: Option<String>,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct TasksCreateRequest {
    pub title: String,
    pub priority: TaskPriority,
    pub cycle: String,
    pub description: String,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct TasksFormOpenRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct TasksFormUpdateRequest {
    pub title: String,
    pub description: String,
    pub priority: TaskPriority,
    pub cycle: String,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct TasksFormCloseRequest;

#[vmux_api::ui_event(Copy, Eq)]
pub struct TasksFormSubmitRequest;

#[vmux_api::ui_event(Eq)]
pub struct TasksUpdateStatusRequest {
    pub task_id: String,
    pub status: TaskStatus,
}

#[vmux_api::ui_event(Eq)]
pub struct TasksUpdatePriorityRequest {
    pub task_id: String,
    pub priority: TaskPriority,
}

#[vmux_api::ui_event(Eq)]
pub struct TasksDeleteRequest {
    pub task_id: String,
}

#[vmux_api::ui_event(Eq)]
pub struct TasksLaunchSessionRequest {
    pub task_id: String,
}

#[cfg(test)]
mod frontmatter_tests {
    use super::*;

    #[test]
    fn parses_crlf_frontmatter_and_sanitizes_single_line_fields() {
        let crlf = "---\r\nid: TSK-9\r\ntitle: Fix CRLF\r\nstatus: in_progress\r\npriority: high\r\ncycle: Sprint 2\r\nlabels: [bug, io]\r\nbranch: fix/crlf\r\n---\r\n\r\nBody text\r\n";
        let parsed = TaskItem::try_from(("fallback", crlf)).expect("parse crlf");
        assert_eq!(parsed.id, "TSK-9");
        assert_eq!(parsed.title, "Fix CRLF");
        assert_eq!(parsed.status, TaskStatus::InProgress);
        assert_eq!(parsed.priority, TaskPriority::High);
        assert_eq!(parsed.cycle, "Sprint 2");
        assert_eq!(parsed.labels, vec!["bug", "io"]);
        assert_eq!(parsed.branch, "fix/crlf");
        assert_eq!(parsed.description, "Body text");

        let hostile = TaskItem {
            id: "TSK-10".to_string(),
            title: "Line1\r\n---\nInjected".to_string(),
            branch: "main\nstatus: done".to_string(),
            labels: vec!["ok\r\n---".to_string()],
            ..Default::default()
        };
        let encoded = String::from(&hostile);
        let roundtrip = TaskItem::try_from(("TSK-10", encoded.as_str())).expect("roundtrip");
        assert_eq!(roundtrip.status, TaskStatus::Backlog);
        assert!(!roundtrip.branch.contains('\n'));
    }
}
