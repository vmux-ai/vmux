use vmux_git::review::ReviewDraftComment;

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
