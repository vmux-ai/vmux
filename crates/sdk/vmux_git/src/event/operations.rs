use bevy_ecs::prelude::{Entity, EntityEvent};

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct AmendRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct CheckoutCommitRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub commit: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct CherryPickRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub commit: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct CreateBranchRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub branch: String,
    pub start_point: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct DeleteBranchRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub branch: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct FastForwardRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub branch: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct MergeRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub branch: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct RebaseRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub branch: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct RevertRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub commit: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct StashDropRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub reference: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct StashPopRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub reference: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct StashPushRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
}
