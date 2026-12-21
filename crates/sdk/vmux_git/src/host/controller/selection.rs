use std::path::Path;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    GitBranchCollectionSelectRequest, GitBranchDiffSelectRequest, GitBranchDraftRequest,
    GitBranchFileSelectRequest, GitBranchPromptCloseRequest, GitBranchPromptOpenRequest,
    GitBranchSelectRequest, GitBranchSubmitRequest, GitCommitDraftRequest, GitCommitRequest,
    GitCommitSelectRequest, GitCommitSubmitRequest, GitCreateBranchRequest, GitDeleteBranchRequest,
    GitDiscardFileRequest, GitDiscardRequest, GitFileSelectRequest, GitStashSelectRequest,
};
use crate::state::{GitBranchCollection, GitBranchPrompt, GitPageControllerState, GitPanel};

use super::super::state::GitState;
use super::{ControllerBranchCatalog, SelectedBranchFile};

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
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    let Some(entry) = repository
        .files
        .iter()
        .find(|entry| entry.path_bytes == trigger.event().payload.path_bytes)
    else {
        return;
    };
    controller.focused_panel = GitPanel::Files;
    controller.selected_commit.clear();
    controller.selected_path.clone_from(&entry.path);
    controller.selected_path_bytes.clone_from(&entry.path_bytes);
    controller.selected_abs_path = Path::new(&repository.repo_root)
        .join(&entry.path)
        .to_string_lossy()
        .into_owned();
}

fn branch_file_select_request(
    trigger: On<UiEvent<GitBranchFileSelectRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
) {
    let Ok((state, mut controller)) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let _ = SelectedBranchFile::from((
        &mut *controller,
        trigger.event().payload.path_bytes.as_slice(),
        state.snapshot.branch_files.as_slice(),
        state.snapshot.branch_diff_paths.as_slice(),
    ));
}

fn select_branch_collection(
    trigger: On<UiEvent<GitBranchCollectionSelectRequest>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller.branch_collection = trigger.event().payload.collection;
}

fn branch_select_request(
    trigger: On<UiEvent<GitBranchSelectRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
) {
    let Ok((state, mut controller)) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    let reference = &trigger.event().payload.reference;
    if !ControllerBranchCatalog(repository)
        .collection_contains(controller.branch_collection, reference)
    {
        return;
    }
    controller.focused_panel = GitPanel::Branches;
    controller.selected_commit.clear();
    controller.selected_branch.clone_from(reference);
    controller.selected_branch_collection = controller.branch_collection;
    controller.selected_branch_path.clear();
    controller.selected_branch_path_bytes.clear();
}

fn branch_diff_select_request(
    trigger: On<UiEvent<GitBranchDiffSelectRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
) {
    let Ok((state, mut controller)) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    controller.branch_collection = GitBranchCollection::Local;
    controller.selected_branch_collection = GitBranchCollection::Local;
    controller.selected_branch.clone_from(&repository.branch);
    controller.selected_branch_path.clear();
    controller.selected_branch_path_bytes.clear();
    controller.focused_panel = GitPanel::Branches;
    controller.selected_commit.clear();
}

fn commit_select_request(
    trigger: On<UiEvent<GitCommitSelectRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
) {
    let Ok((state, mut controller)) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    let commit = &trigger.event().payload.commit;
    if !repository.commits.iter().any(|entry| entry.sha == *commit) {
        return;
    }
    controller.focused_panel = GitPanel::Commits;
    controller.selected_commit.clone_from(commit);
}

fn stash_select_request(
    trigger: On<UiEvent<GitStashSelectRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
) {
    let Ok((state, mut controller)) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    let reference = &trigger.event().payload.reference;
    if !repository
        .stashes
        .iter()
        .any(|entry| entry.reference == *reference)
    {
        return;
    }
    controller.focused_panel = GitPanel::Stash;
    controller.selected_commit.clear();
    controller.selected_stash.clone_from(reference);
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
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    let Some(entry) = repository.files.iter().find(|entry| {
        entry.path_bytes == trigger.event().payload.path_bytes && entry.can_discard()
    }) else {
        return;
    };
    controller.focused_panel = GitPanel::Files;
    if controller.confirm_discard == entry.path_bytes {
        controller.confirm_discard.clear();
        commands.trigger(UiEvent {
            page: webview,
            payload: GitDiscardRequest {
                repo_root: repository.repo_root.clone(),
                path: Path::new(&repository.repo_root)
                    .join(&entry.path)
                    .to_string_lossy()
                    .into_owned(),
                path_bytes: entry.path_bytes.clone(),
            },
        });
    } else {
        controller.confirm_discard.clone_from(&entry.path_bytes);
    }
}

fn open_branch_prompt(
    trigger: On<UiEvent<GitBranchPromptOpenRequest>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller.branch_prompt = Some(trigger.event().payload.prompt.clone());
    controller.branch_draft.clear();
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
