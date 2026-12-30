use std::path::Path;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    BranchCollectionSelectRequest, BranchDiffSelectRequest, BranchDraftRequest,
    BranchFileSelectRequest, BranchPromptCloseRequest, BranchPromptOpenRequest,
    BranchSelectRequest, BranchSubmitRequest, CommitDraftRequest, CommitRequest,
    CommitSelectRequest, CommitSubmitRequest, CreateBranchRequest, DeleteBranchRequest,
    DiscardFileRequest, DiscardRequest, FileSelectRequest, FileStatus, StashSelectRequest,
};
use crate::state::{BranchCollection, BranchPrompt, PageControllerState, Panel};

use super::{GitPageController, SelectedBranchFile};

pub(super) struct SelectionPlugin;

impl Plugin for SelectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            FileSelectRequest,
            BranchFileSelectRequest,
            BranchCollectionSelectRequest,
            BranchSelectRequest,
            BranchDiffSelectRequest,
            CommitSelectRequest,
            StashSelectRequest,
            DiscardFileRequest,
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
    trigger: On<UiEvent<FileSelectRequest>>,
    mut pages: Query<GitPageController>,
) {
    let Ok(mut page) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = page.state.snapshot.repository.as_ref() else {
        return;
    };
    let Some(entry) = repository
        .files
        .iter()
        .find(|entry| entry.path_bytes == trigger.event().payload.path_bytes)
    else {
        return;
    };
    page.controller.focused_panel = Panel::Files;
    page.controller.selected_commit.clear();
    page.controller.selected_path.clone_from(&entry.path);
    page.controller
        .selected_path_bytes
        .clone_from(&entry.path_bytes);
    page.controller.selected_abs_path = Path::new(&repository.repo_root)
        .join(&entry.path)
        .to_string_lossy()
        .into_owned();
}

fn branch_file_select_request(
    trigger: On<UiEvent<BranchFileSelectRequest>>,
    mut pages: Query<GitPageController>,
) {
    let Ok(mut page) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let _ = SelectedBranchFile::from((
        &mut *page.controller,
        trigger.event().payload.path_bytes.as_slice(),
        page.state.snapshot.branch_files.as_slice(),
        page.state.snapshot.branch_diff_paths.as_slice(),
    ));
}

fn select_branch_collection(
    trigger: On<UiEvent<BranchCollectionSelectRequest>>,
    mut pages: Query<&mut PageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller.branch_collection = trigger.event().payload.collection;
}

fn branch_select_request(
    trigger: On<UiEvent<BranchSelectRequest>>,
    mut pages: Query<GitPageController>,
) {
    let Ok(mut page) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = page.state.snapshot.repository.as_ref() else {
        return;
    };
    let reference = &trigger.event().payload.reference;
    let contains = match page.controller.branch_collection {
        BranchCollection::Local => repository
            .branches
            .iter()
            .any(|entry| entry.name == *reference),
        BranchCollection::Remote => repository
            .remote_branches
            .iter()
            .any(|entry| entry.name == *reference),
        BranchCollection::Tags => repository.tags.iter().any(|entry| entry.name == *reference),
    };
    if !contains {
        return;
    }
    page.controller.focused_panel = Panel::Branches;
    page.controller.selected_commit.clear();
    page.controller.selected_branch.clone_from(reference);
    page.controller.selected_branch_collection = page.controller.branch_collection;
    page.controller.selected_branch_path.clear();
    page.controller.selected_branch_path_bytes.clear();
}

fn branch_diff_select_request(
    trigger: On<UiEvent<BranchDiffSelectRequest>>,
    mut pages: Query<GitPageController>,
) {
    let Ok(mut page) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = page.state.snapshot.repository.as_ref() else {
        return;
    };
    page.controller.branch_collection = BranchCollection::Local;
    page.controller.selected_branch_collection = BranchCollection::Local;
    page.controller
        .selected_branch
        .clone_from(&repository.branch);
    page.controller.selected_branch_path.clear();
    page.controller.selected_branch_path_bytes.clear();
    page.controller.focused_panel = Panel::Branches;
    page.controller.selected_commit.clear();
}

fn commit_select_request(
    trigger: On<UiEvent<CommitSelectRequest>>,
    mut pages: Query<GitPageController>,
) {
    let Ok(mut page) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = page.state.snapshot.repository.as_ref() else {
        return;
    };
    let commit = &trigger.event().payload.commit;
    if !repository.commits.iter().any(|entry| entry.sha == *commit) {
        return;
    }
    page.controller.focused_panel = Panel::Commits;
    page.controller.selected_commit.clone_from(commit);
}

fn stash_select_request(
    trigger: On<UiEvent<StashSelectRequest>>,
    mut pages: Query<GitPageController>,
) {
    let Ok(mut page) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let Some(repository) = page.state.snapshot.repository.as_ref() else {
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
    page.controller.focused_panel = Panel::Stash;
    page.controller.selected_commit.clear();
    page.controller.selected_stash.clone_from(reference);
}

fn discard_file_request(
    trigger: On<UiEvent<DiscardFileRequest>>,
    mut pages: Query<GitPageController>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(mut page) = pages.get_mut(webview) else {
        return;
    };
    let Some(repository) = page.state.snapshot.repository.as_ref() else {
        return;
    };
    let Some(entry) = repository.files.iter().find(|entry| {
        entry.path_bytes == trigger.event().payload.path_bytes
            && entry.unstaged
            && entry.status != FileStatus::Untracked
    }) else {
        return;
    };
    page.controller.focused_panel = Panel::Files;
    if page.controller.confirm_discard == entry.path_bytes {
        page.controller.confirm_discard.clear();
        commands.trigger(UiEvent {
            page: webview,
            payload: DiscardRequest {
                repo_root: repository.repo_root.clone(),
                path: Path::new(&repository.repo_root)
                    .join(&entry.path)
                    .to_string_lossy()
                    .into_owned(),
                path_bytes: entry.path_bytes.clone(),
            },
        });
    } else {
        page.controller
            .confirm_discard
            .clone_from(&entry.path_bytes);
    }
}

fn open_branch_prompt(
    trigger: On<UiEvent<BranchPromptOpenRequest>>,
    mut pages: Query<&mut PageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller.branch_prompt = Some(trigger.event().payload.prompt.clone());
    controller.branch_draft.clear();
}

fn close_branch_prompt(
    trigger: On<UiEvent<BranchPromptCloseRequest>>,
    mut pages: Query<&mut PageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller.branch_prompt = None;
    controller.branch_draft.clear();
}

fn edit_branch_draft(
    trigger: On<UiEvent<BranchDraftRequest>>,
    mut pages: Query<&mut PageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller
        .branch_draft
        .clone_from(&trigger.event().payload.draft);
}

fn submit_branch(
    trigger: On<UiEvent<BranchSubmitRequest>>,
    mut pages: Query<GitPageController>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(mut page) = pages.get_mut(webview) else {
        return;
    };
    let Some(prompt) = page.controller.branch_prompt.clone() else {
        return;
    };
    let repo_root = page.state.snapshot.workspace.clone();
    match prompt {
        BranchPrompt::Create { base } => {
            let branch = page.controller.branch_draft.trim().to_string();
            if branch.is_empty() {
                return;
            }
            commands.trigger(UiEvent {
                page: webview,
                payload: CreateBranchRequest {
                    repo_root,
                    branch,
                    start_point: base,
                },
            });
        }
        BranchPrompt::Delete { branch } => {
            commands.trigger(UiEvent {
                page: webview,
                payload: DeleteBranchRequest { repo_root, branch },
            });
        }
    }
    page.controller.branch_prompt = None;
    page.controller.branch_draft.clear();
}

fn edit_commit_draft(
    trigger: On<UiEvent<CommitDraftRequest>>,
    mut pages: Query<&mut PageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller
        .commit_message
        .clone_from(&trigger.event().payload.message);
}

fn submit_commit(
    trigger: On<UiEvent<CommitSubmitRequest>>,
    mut pages: Query<GitPageController>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(mut page) = pages.get_mut(webview) else {
        return;
    };
    let message = page.controller.commit_message.trim().to_string();
    if message.is_empty()
        || !page.controller.operations.commit
        || !page.controller.commit_pending.is_empty()
    {
        return;
    }
    page.controller.commit_pending.clone_from(&message);
    commands.trigger(UiEvent {
        page: webview,
        payload: CommitRequest {
            path: page.state.snapshot.workspace.clone(),
            message,
        },
    });
}
