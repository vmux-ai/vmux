use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    GitBranchCollectionSelectRequest, GitBranchDiffSelectRequest, GitBranchDraftRequest,
    GitBranchFileSelectRequest, GitBranchPromptCloseRequest, GitBranchPromptOpenRequest,
    GitBranchSelectRequest, GitBranchSubmitRequest, GitCommitDraftRequest, GitCommitRequest,
    GitCommitSelectRequest, GitCommitSubmitRequest, GitCreateBranchRequest, GitDeleteBranchRequest,
    GitDiscardFileRequest, GitFileSelectRequest, GitStashSelectRequest,
};
use crate::state::{GitBranchPrompt, GitPageControllerState};

use super::super::state::GitState;

pub(super) struct SelectionPlugin;

impl Plugin for SelectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            GitFileSelectRequest,
            GitBranchFileSelectRequest,
            GitBranchCollectionSelectRequest,
            GitBranchSelectRequest,
            GitBranchDiffSelectRequest,
            GitCommitSelectRequest,
            GitStashSelectRequest,
            GitDiscardFileRequest,
        )>())
        .add_observer(file_select_request)
        .add_observer(branch_file_select_request)
        .add_observer(select_branch_collection)
        .add_observer(branch_select_request)
        .add_observer(branch_diff_select_request)
        .add_observer(commit_select_request)
        .add_observer(stash_select_request)
        .add_observer(discard_file_request)
        .add_observer(open_branch_prompt)
        .add_observer(close_branch_prompt)
        .add_observer(edit_branch_draft)
        .add_observer(submit_branch)
        .add_observer(edit_commit_draft)
        .add_observer(submit_commit);
    }
}

fn file_select_request(
    trigger: On<UiEvent<GitFileSelectRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
) {
    let Ok((state, mut controller)) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = crate::host::state::GitStateOps(state).repository() else {
        return;
    };
    super::ControllerSelection(&mut controller)
        .select_file(&trigger.event().payload.path_bytes, repository);
}

fn branch_file_select_request(
    trigger: On<UiEvent<GitBranchFileSelectRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
) {
    let Ok((state, mut controller)) = pages.get_mut(trigger.event().page) else {
        return;
    };
    super::ControllerSelection(&mut controller).select_branch_file(
        &trigger.event().payload.path_bytes,
        &state.snapshot.branch_files,
        &state.snapshot.branch_diff_paths,
    );
}

fn select_branch_collection(
    trigger: On<UiEvent<GitBranchCollectionSelectRequest>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    super::ControllerSelection(&mut controller)
        .select_branch_collection(trigger.event().payload.collection);
}

fn branch_select_request(
    trigger: On<UiEvent<GitBranchSelectRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
) {
    let Ok((state, mut controller)) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = crate::host::state::GitStateOps(state).repository() else {
        return;
    };
    let reference = &trigger.event().payload.reference;
    super::ControllerSelection(&mut controller).select_branch(reference, repository);
}

fn branch_diff_select_request(
    trigger: On<UiEvent<GitBranchDiffSelectRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
) {
    let Ok((state, mut controller)) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = crate::host::state::GitStateOps(state).repository() else {
        return;
    };
    super::ControllerSelection(&mut controller).select_branch_diff(repository);
}

fn commit_select_request(
    trigger: On<UiEvent<GitCommitSelectRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
) {
    let Ok((state, mut controller)) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = crate::host::state::GitStateOps(state).repository() else {
        return;
    };
    super::ControllerSelection(&mut controller)
        .select_commit(&trigger.event().payload.commit, repository);
}

fn stash_select_request(
    trigger: On<UiEvent<GitStashSelectRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
) {
    let Ok((state, mut controller)) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = crate::host::state::GitStateOps(state).repository() else {
        return;
    };
    super::ControllerSelection(&mut controller)
        .select_stash(&trigger.event().payload.reference, repository);
}

fn discard_file_request(
    trigger: On<UiEvent<GitDiscardFileRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok((state, mut controller)) = pages.get_mut(webview) else {
        return;
    };
    let Some(repository) = crate::host::state::GitStateOps(state).repository() else {
        return;
    };
    if let Some(payload) = super::ControllerHistory(&mut controller)
        .discard_file(&trigger.event().payload.path_bytes, repository)
    {
        commands.trigger(UiEvent {
            page: webview,
            payload,
        });
    }
}

fn open_branch_prompt(
    trigger: On<UiEvent<GitBranchPromptOpenRequest>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    super::ControllerUrl(&mut controller)
        .open_branch_prompt(trigger.event().payload.prompt.clone());
}

fn close_branch_prompt(
    trigger: On<UiEvent<GitBranchPromptCloseRequest>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller.branch_prompt = None;
    controller.branch_draft.clear();
}

fn edit_branch_draft(
    trigger: On<UiEvent<GitBranchDraftRequest>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller
        .branch_draft
        .clone_from(&trigger.event().payload.draft);
}

fn submit_branch(
    trigger: On<UiEvent<GitBranchSubmitRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok((state, mut controller)) = pages.get_mut(webview) else {
        return;
    };
    let Some(prompt) = controller.branch_prompt.clone() else {
        return;
    };
    let repo_root = state.snapshot.workspace.clone();
    match prompt {
        GitBranchPrompt::Create { base } => {
            let branch = controller.branch_draft.trim().to_string();
            if branch.is_empty() {
                return;
            }
            commands.trigger(UiEvent {
                page: webview,
                payload: GitCreateBranchRequest {
                    repo_root,
                    branch,
                    start_point: base,
                },
            });
        }
        GitBranchPrompt::Delete { branch } => {
            commands.trigger(UiEvent {
                page: webview,
                payload: GitDeleteBranchRequest { repo_root, branch },
            });
        }
    }
    controller.branch_prompt = None;
    controller.branch_draft.clear();
}

fn edit_commit_draft(
    trigger: On<UiEvent<GitCommitDraftRequest>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller
        .commit_message
        .clone_from(&trigger.event().payload.message);
}

fn submit_commit(
    trigger: On<UiEvent<GitCommitSubmitRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok((state, mut controller)) = pages.get_mut(webview) else {
        return;
    };
    let message = controller.commit_message.trim().to_string();
    if message.is_empty() || !controller.operations.commit || !controller.commit_pending.is_empty()
    {
        return;
    }
    controller.commit_pending.clone_from(&message);
    commands.trigger(UiEvent {
        page: webview,
        payload: GitCommitRequest {
            path: state.snapshot.workspace.clone(),
            message,
        },
    });
}
