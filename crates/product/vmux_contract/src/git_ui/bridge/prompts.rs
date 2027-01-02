use bevy_app::{App, Plugin};
use vmux_ecs::UiEventTriggerPlugin;
use vmux_git::event as headless;

use super::super::contract::{
    BranchDraftRequest, BranchPromptCloseRequest, BranchPromptOpenRequest, BranchSubmitRequest,
    CommitDraftRequest, CommitSubmitRequest, DiscardFileRequest, RepositoryPickerRequest,
    RepositoryRequest, RepositorySummaryRequest, StashSelectRequest,
};

pub(super) struct PromptsBridgePlugin;

impl Plugin for PromptsBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventTriggerPlugin::<StashSelectRequest, headless::StashSelectRequest> {
                map: |page, p| headless::StashSelectRequest {
                    page,
                    reference: p.reference.clone(),
                },
            },
            UiEventTriggerPlugin::<DiscardFileRequest, headless::DiscardFileRequest> {
                map: |page, p| headless::DiscardFileRequest {
                    page,
                    path_bytes: p.path_bytes.clone(),
                },
            },
            UiEventTriggerPlugin::<BranchPromptOpenRequest, headless::BranchPromptOpenRequest> {
                map: |page, p| headless::BranchPromptOpenRequest {
                    page,
                    prompt: p.prompt.clone(),
                },
            },
            UiEventTriggerPlugin::<BranchPromptCloseRequest, headless::BranchPromptCloseRequest> {
                map: |page, _| headless::BranchPromptCloseRequest { page },
            },
            UiEventTriggerPlugin::<BranchDraftRequest, headless::BranchDraftRequest> {
                map: |page, p| headless::BranchDraftRequest {
                    page,
                    draft: p.draft.clone(),
                },
            },
            UiEventTriggerPlugin::<BranchSubmitRequest, headless::BranchSubmitRequest> {
                map: |page, _| headless::BranchSubmitRequest { page },
            },
            UiEventTriggerPlugin::<CommitDraftRequest, headless::CommitDraftRequest> {
                map: |page, p| headless::CommitDraftRequest {
                    page,
                    message: p.message.clone(),
                },
            },
            UiEventTriggerPlugin::<CommitSubmitRequest, headless::CommitSubmitRequest> {
                map: |page, _| headless::CommitSubmitRequest { page },
            },
            UiEventTriggerPlugin::<RepositoryRequest, headless::RepositoryRequest> {
                map: |page, p| headless::RepositoryRequest {
                    page,
                    path: p.path.clone(),
                    label: p.label.clone(),
                    branch: p.branch.clone(),
                    commit: p.commit.clone(),
                    request_id: p.request_id,
                },
            },
            UiEventTriggerPlugin::<RepositoryPickerRequest, headless::RepositoryPickerRequest> {
                map: |page, p| headless::RepositoryPickerRequest {
                    page,
                    path: p.path.clone(),
                },
            },
            UiEventTriggerPlugin::<RepositorySummaryRequest, headless::RepositorySummaryRequest> {
                map: |page, p| headless::RepositorySummaryRequest {
                    page,
                    roots: p.roots.clone(),
                },
            },
        ));
    }
}
