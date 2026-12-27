use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::path::PathBuf;

#[cfg(feature = "host")]
pub use host::{
    CancelRequest, RefreshRequest, RunRequest, SelectJobRequest, SelectRequest, Session, Snapshot,
    WorkflowPlugin,
};
pub use plan::{DiscoveredWorkflows, PlannedDag};
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
pub use runner::{RunSignal, StageExecution, StageRun};
use serde::{Deserialize, Serialize};

#[cfg(feature = "host")]
mod host;
mod plan;
mod platform;
mod runner;
#[cfg(feature = "ui")]
pub mod ui;

#[derive(
    Clone,
    Copy,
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
pub enum RunStatus {
    #[default]
    Idle,
    Pending,
    Running,
    Succeeded,
    Failed,
    Canceled,
    Skipped,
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
pub struct SummaryRow {
    pub id: String,
    pub name: String,
    pub relative_path: String,
    pub job_count: u32,
    pub step_count: u32,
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
pub struct StepNodeView {
    pub name: String,
    pub status: RunStatus,
    pub duration_ms: Option<u64>,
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
pub struct JobNodeView {
    pub id: String,
    pub name: String,
    pub needs: Vec<String>,
    pub stage: u32,
    pub status: RunStatus,
    pub steps: Vec<StepNodeView>,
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
pub struct SlashEntry {
    pub id: String,
    pub slash: String,
    pub title: String,
    pub description: String,
    pub tools: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepSpec {
    pub name: String,
    pub script: String,
    pub workdir: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub continue_on_error: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobSpec {
    pub id: String,
    pub needs: Vec<String>,
    pub stage: u32,
    pub steps: Vec<StepSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkflowError {
    NotFound(String),
    InvalidYaml(String),
    EmptyDocument,
    MissingJobs(String),
    UnknownDependency { job: String, dependency: String },
    JobNotFound(String),
    Cycle,
    Io(String),
}

impl Display for WorkflowError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(formatter, "Workflow '{id}' not found"),
            Self::InvalidYaml(error) => write!(formatter, "Invalid YAML: {error}"),
            Self::EmptyDocument => formatter.write_str("Workflow YAML document is empty"),
            Self::MissingJobs(name) => {
                write!(formatter, "Workflow '{name}' has no 'jobs' mapping")
            }
            Self::UnknownDependency { job, dependency } => {
                write!(formatter, "Job '{job}' needs unknown job '{dependency}'")
            }
            Self::JobNotFound(job) => write!(formatter, "Job '{job}' not found"),
            Self::Cycle => formatter.write_str("Workflow job 'needs' graph contains a cycle"),
            Self::Io(error) => formatter.write_str(error),
        }
    }
}

impl Error for WorkflowError {}
