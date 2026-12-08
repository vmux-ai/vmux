#[vmux_api::contract(Default, Eq)]
pub struct GitReviewDraftComment {
    pub id: u64,
    pub path: String,
    pub line: u32,
    pub side: String,
    pub body: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct GitReviewUiState {
    pub open: bool,
    pub pr_number: String,
    pub event: String,
    pub summary: String,
    pub comments: Vec<GitReviewDraftComment>,
    pub submitting: bool,
    pub status: String,
    pub error: String,
}

#[vmux_api::ui_event]
pub struct GitReviewToggleRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct GitReviewDraftAddRequest {
    pub path: String,
    pub line: u32,
    pub side: String,
    pub body: String,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct GitReviewDraftRemoveRequest {
    pub id: u64,
}

#[vmux_api::ui_event]
pub struct GitReviewDraftClearRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct GitReviewSubmitRequest {
    pub repo_root: String,
    pub pr_number: String,
    pub event: String,
    pub summary: String,
}
