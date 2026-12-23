use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    FileGitBranch, FileGitBranchesRequest, GitCommitDraftRequest, GitCommitRequest,
    GitCommitSubmitRequest,
};

use super::super::repository::{GitRepository, RepositoryExt};
use super::super::runtime::{GitRuntime, GitTask};
use super::{FileGit, StatusSet};

pub(super) struct FileEditorPlugin;

impl Plugin for FileEditorPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<FileGitBranchesRequest>())
            .add_observer(load_branches)
            .add_observer(edit_commit)
            .add_observer(submit_commit)
            .add_systems(
                Update,
                (start_branch_tasks, poll_branch_tasks)
                    .chain()
                    .in_set(StatusSet::Branches),
            );
    }
}

#[derive(Component)]
struct FileBranchesTask {
    webview: Entity,
    document: u64,
    repo_root: String,
    branch: String,
    task: GitTask<Result<Vec<FileGitBranch>, String>>,
}

#[derive(Component)]
struct PendingFileBranches;

fn load_branches(
    trigger: On<UiEvent<FileGitBranchesRequest>>,
    files: Query<&FileGit>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(file) = files.get(webview) else {
        return;
    };
    if file.state.branches_loading || file.state.repo_root.is_empty() {
        return;
    }
    commands.entity(webview).try_insert(PendingFileBranches);
}

fn start_branch_tasks(
    mut files: Query<(Entity, &mut FileGit), With<PendingFileBranches>>,
    runtime: Res<GitRuntime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (webview, mut file) in &mut files {
        if file.state.branches_loading || file.state.repo_root.is_empty() {
            commands.entity(webview).remove::<PendingFileBranches>();
            continue;
        }
        let document = file.document;
        let repo_root = file.state.repo_root.clone();
        let branch = file.state.branch.clone();
        let root = PathBuf::from(&repo_root);
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || {
                GitRepository::at(root)
                    .file_branches()
                    .map_err(|error| error.0)
            })
            .ok()
        else {
            continue;
        };
        file.state.branches_loading = true;
        commands.entity(webview).remove::<PendingFileBranches>();
        commands.spawn(FileBranchesTask {
            webview,
            document,
            repo_root,
            branch,
            task,
        });
    }
}

fn poll_branch_tasks(
    mut tasks: Query<(Entity, &mut FileBranchesTask)>,
    mut files: Query<&mut FileGit>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let Some(result) = task.task.poll() else {
            continue;
        };
        if let Ok(mut file) = files.get_mut(task.webview)
            && file.document == task.document
            && file.state.repo_root == task.repo_root
            && file.state.branch == task.branch
        {
            file.state.branches_loading = false;
            match result {
                Ok(Ok(branches)) => {
                    file.state.branches = branches;
                    file.state.branches_loaded = true;
                }
                Ok(Err(message)) => file.state.message = message,
                Err(_) => {}
            }
        }
        commands.entity(entity).despawn();
    }
}

fn edit_commit(trigger: On<UiEvent<GitCommitDraftRequest>>, mut files: Query<&mut FileGit>) {
    let Ok(mut file) = files.get_mut(trigger.event().page) else {
        return;
    };
    file.state
        .commit_message
        .clone_from(&trigger.event().payload.message);
}

fn submit_commit(
    trigger: On<UiEvent<GitCommitSubmitRequest>>,
    mut files: Query<&mut FileGit>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(mut file) = files.get_mut(webview) else {
        return;
    };
    let message = file.state.commit_message.trim().to_string();
    if message.is_empty() || file.state.staged_count == 0 || !file.state.commit_pending.is_empty() {
        return;
    }
    let path = file.state.repo_root.clone();
    if path.is_empty() {
        return;
    }
    file.state.commit_pending.clone_from(&message);
    commands.trigger(UiEvent {
        page: webview,
        payload: GitCommitRequest { path, message },
    });
}
