#[vmux_api::contract(Eq, Default)]
pub struct WorkflowRow {
    pub id: String,
    pub slash: String,
    pub title: String,
    pub description: String,
    pub icon: String,
    #[serde(default)]
    pub default_tools: Vec<String>,
    #[serde(default)]
    pub optional_tools: Vec<String>,
    #[serde(default)]
    pub background: bool,
}

#[vmux_api::contract(Eq, Default)]
pub struct ActiveWorkflowRunRow {
    pub run_id: String,
    pub workflow_id: String,
    pub title: String,
    pub phase: String,
    pub awaiting_approval: bool,
    pub session_url: String,
}

#[vmux_api::ui_event(Eq)]
pub struct RunWorkflowRequest {
    pub workflow_id: String,
    #[serde(default)]
    pub target_url: Option<String>,
    #[serde(default)]
    pub selected_tools: Vec<String>,
    #[serde(default)]
    pub extra_prompt: Option<String>,
}

#[vmux_api::ui_event(Eq)]
pub struct CancelWorkflowRunRequest {
    pub run_id: String,
}

#[vmux_api::ui_event(Eq)]
pub struct OpenWorkflowSessionRequest {
    pub run_id: String,
}
