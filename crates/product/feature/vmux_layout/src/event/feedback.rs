use vmux_ecs::feedback::{ConfirmRequest, ToastEntry, ToastSeverity};

#[vmux_api::contract(Copy, Default, Eq)]
pub enum FeedbackToastSeverity {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

impl From<ToastSeverity> for FeedbackToastSeverity {
    fn from(severity: ToastSeverity) -> Self {
        match severity {
            ToastSeverity::Info => Self::Info,
            ToastSeverity::Success => Self::Success,
            ToastSeverity::Warning => Self::Warning,
            ToastSeverity::Error => Self::Error,
        }
    }
}

#[vmux_api::contract(Eq)]
pub struct FeedbackToastRow {
    pub id: u64,
    pub severity: FeedbackToastSeverity,
    pub title: String,
    pub detail: Option<String>,
    pub action_label: Option<String>,
}

impl From<&ToastEntry> for FeedbackToastRow {
    fn from(entry: &ToastEntry) -> Self {
        Self {
            id: entry.id,
            severity: FeedbackToastSeverity::from(entry.severity),
            title: entry.title.clone(),
            detail: entry.detail.clone(),
            action_label: entry.action_label.clone(),
        }
    }
}

#[vmux_api::contract(Eq)]
pub struct FeedbackConfirmPrompt {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    pub cancel_label: String,
    pub destructive: bool,
}

impl From<&ConfirmRequest> for FeedbackConfirmPrompt {
    fn from(request: &ConfirmRequest) -> Self {
        Self {
            id: request.id,
            title: request.title.clone(),
            body: request.body.clone(),
            confirm_label: request.confirm_label.clone(),
            cancel_label: request.cancel_label.clone(),
            destructive: request.destructive,
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct FeedbackUiState {
    pub toasts: Vec<FeedbackToastRow>,
    pub confirm: Option<FeedbackConfirmPrompt>,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct DismissToastUiRequest {
    pub id: u64,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct TriggerToastActionUiRequest {
    pub id: u64,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct ResolveConfirmPromptUiRequest {
    pub id: u64,
    pub confirmed: bool,
}
