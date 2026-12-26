pub use vmux_api::git::{GitReviewDraftComment, GitReviewRemoteComment, GitReviewUiState};

#[vmux_api::ui_event]
pub struct GitReviewToggleRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct GitReviewSyncRequest {
    pub repo_root: String,
    pub pr_number: String,
}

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
    pub extra_comments: Vec<GitReviewDraftComment>,
}
