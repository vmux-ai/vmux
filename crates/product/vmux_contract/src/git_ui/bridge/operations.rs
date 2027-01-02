use bevy_app::{App, Plugin};
use vmux_ecs::UiEventTriggerPlugin;
use vmux_git::event as headless;

use super::super::contract::{
    AmendRequest, CheckoutCommitRequest, CherryPickRequest, CreateBranchRequest,
    DeleteBranchRequest, FastForwardRequest, MergeRequest, RebaseRequest, RevertRequest,
    StashDropRequest, StashPopRequest, StashPushRequest,
};

pub(super) struct OperationsBridgePlugin;

impl Plugin for OperationsBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventTriggerPlugin::<AmendRequest, headless::AmendRequest> {
                map: |page, p| headless::AmendRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                },
            },
            UiEventTriggerPlugin::<CheckoutCommitRequest, headless::CheckoutCommitRequest> {
                map: |page, p| headless::CheckoutCommitRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    commit: p.commit.clone(),
                },
            },
            UiEventTriggerPlugin::<CherryPickRequest, headless::CherryPickRequest> {
                map: |page, p| headless::CherryPickRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    commit: p.commit.clone(),
                },
            },
            UiEventTriggerPlugin::<CreateBranchRequest, headless::CreateBranchRequest> {
                map: |page, p| headless::CreateBranchRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    branch: p.branch.clone(),
                    start_point: p.start_point.clone(),
                },
            },
            UiEventTriggerPlugin::<DeleteBranchRequest, headless::DeleteBranchRequest> {
                map: |page, p| headless::DeleteBranchRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    branch: p.branch.clone(),
                },
            },
            UiEventTriggerPlugin::<FastForwardRequest, headless::FastForwardRequest> {
                map: |page, p| headless::FastForwardRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    branch: p.branch.clone(),
                },
            },
            UiEventTriggerPlugin::<MergeRequest, headless::MergeRequest> {
                map: |page, p| headless::MergeRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    branch: p.branch.clone(),
                },
            },
            UiEventTriggerPlugin::<RebaseRequest, headless::RebaseRequest> {
                map: |page, p| headless::RebaseRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    branch: p.branch.clone(),
                },
            },
            UiEventTriggerPlugin::<RevertRequest, headless::RevertRequest> {
                map: |page, p| headless::RevertRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    commit: p.commit.clone(),
                },
            },
            UiEventTriggerPlugin::<StashDropRequest, headless::StashDropRequest> {
                map: |page, p| headless::StashDropRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    reference: p.reference.clone(),
                },
            },
            UiEventTriggerPlugin::<StashPopRequest, headless::StashPopRequest> {
                map: |page, p| headless::StashPopRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    reference: p.reference.clone(),
                },
            },
            UiEventTriggerPlugin::<StashPushRequest, headless::StashPushRequest> {
                map: |page, p| headless::StashPushRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                },
            },
        ));
    }
}
