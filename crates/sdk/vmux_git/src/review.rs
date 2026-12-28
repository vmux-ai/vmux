#[vmux_api::contract(Default, Eq)]
pub struct ReviewDraftComment {
    pub id: u64,
    pub path: String,
    pub line: u32,
    pub side: String,
    pub body: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct ReviewRemoteComment {
    pub id: u64,
    pub author: String,
    pub path: String,
    pub line: u32,
    pub side: String,
    pub body: String,
    pub url: String,
    pub created_at: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct ReviewUiState {
    pub open: bool,
    pub pr_number: String,
    pub pr_title: String,
    pub pr_url: String,
    pub pr_state: String,
    pub event: String,
    pub summary: String,
    pub comments: Vec<ReviewDraftComment>,
    pub remote_comments: Vec<ReviewRemoteComment>,
    pub syncing: bool,
    pub submitting: bool,
    pub status: String,
    pub error: String,
}

#[vmux_api::ui_event]
pub struct ReviewToggleRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct ReviewSyncRequest {
    pub repo_root: String,
    pub pr_number: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct ReviewDraftAddRequest {
    pub path: String,
    pub line: u32,
    pub side: String,
    pub body: String,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct ReviewDraftRemoveRequest {
    pub id: u64,
}

#[vmux_api::ui_event]
pub struct ReviewDraftClearRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct ReviewSubmitRequest {
    pub repo_root: String,
    pub pr_number: String,
    pub event: String,
    pub summary: String,
    pub extra_comments: Vec<ReviewDraftComment>,
}
