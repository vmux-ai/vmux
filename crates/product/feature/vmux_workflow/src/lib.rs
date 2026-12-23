#[cfg(feature = "host")]
pub use host::WorkflowPagePlugin;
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
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub enum WorkflowStatus {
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
pub struct WorkflowSummaryRow {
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
    pub status: WorkflowStatus,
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
    pub status: WorkflowStatus,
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
pub struct SlashWorkflowRow {
    pub id: String,
    pub slash: String,
    pub title: String,
    pub description: String,
    pub tools: Vec<String>,
}

#[vmux_api::ui_state(Default)]
pub struct WorkflowUiState {
    pub address: vmux_api::address::PageAddress,
    pub root_path: String,
    pub workflows: Vec<WorkflowSummaryRow>,
    pub slash_workflows: Vec<SlashWorkflowRow>,
    pub selected_workflow: Option<String>,
    pub selected_job: Option<String>,
    pub jobs: Vec<JobNodeView>,
    pub active_run_status: WorkflowStatus,
    pub logs: Vec<String>,
    pub status_error: Option<String>,
}

#[vmux_api::ui_event]
pub struct WorkflowRefreshRequest {
    pub root: Option<String>,
}

#[vmux_api::ui_event]
pub struct WorkflowSelectRequest {
    pub workflow_id: String,
}

#[vmux_api::ui_event]
pub struct WorkflowSelectJobRequest {
    pub job_id: Option<String>,
}

#[vmux_api::ui_event]
pub struct WorkflowRunRequest {
    pub workflow_id: String,
    pub job_id: Option<String>,
}

#[vmux_api::ui_event]
pub struct WorkflowCancelRequest {}
