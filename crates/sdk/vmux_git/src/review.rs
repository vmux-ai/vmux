use bevy_ecs::prelude::{Entity, EntityEvent};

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

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewToggleRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct ReviewSyncRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub pr_number: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct ReviewDraftAddRequest {
    #[event_target]
    pub page: Entity,
    pub path: String,
    pub line: u32,
    pub side: String,
    pub body: String,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewDraftRemoveRequest {
    #[event_target]
    pub page: Entity,
    pub id: u64,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewDraftClearRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct ReviewSubmitRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub pr_number: String,
    pub event: String,
    pub summary: String,
    pub extra_comments: Vec<ReviewDraftComment>,
}
