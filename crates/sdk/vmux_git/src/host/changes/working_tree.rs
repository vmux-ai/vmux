use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    GitCommitRequest, GitDiscardRequest, GitFetchRequest, GitHunkRequest, GitPullRequest,
    GitPushRequest, GitStageAllRequest, GitStageRequest, GitUnstageRequest,
};
use crate::state::GitPageControllerState;

use super::super::job::{
    CommitJob, DiscardJob, FetchJob, HunkJob, PullJob, PushJob, StageAllJob, StageJob, UnstageJob,
};
use super::super::job_runner::GitJob;
use super::super::repository::GitRepository;
use super::super::state::GitState;
use super::super::status::FileGit;
use super::MutationAuthority;

pub(super) struct WorkingTreeChangesPlugin;

impl Plugin for WorkingTreeChangesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            GitStageRequest,
            GitUnstageRequest,
            GitDiscardRequest,
            GitCommitRequest,
            GitFetchRequest,
            GitPullRequest,
            GitPushRequest,
            GitStageAllRequest,
            GitHunkRequest,
        )>())
        .add_observer(stage_request)
        .add_observer(unstage_request)
        .add_observer(discard_request)
        .add_observer(commit_request)
        .add_observer(fetch_request)
        .add_observer(pull_request)
        .add_observer(push_request)
        .add_observer(stage_all_request)
        .add_observer(hunk_request);
    }
}

fn stage_request(
    trigger: On<UiEvent<GitStageRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let Some((repo_root, path)) =
        authority.stage_file(trigger.event().page, &request.path, &request.path_bytes)
    else {
        return;
    };
    commands.spawn((
        GitJob::new(trigger.event().page),
        GitRepository::at(repo_root),
        StageJob { path },
    ));
}

fn unstage_request(
    trigger: On<UiEvent<GitUnstageRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let Some((repo_root, path)) =
        authority.stage_file(trigger.event().page, &request.path, &request.path_bytes)
    else {
        return;
    };
    commands.spawn((
        GitJob::new(trigger.event().page),
        GitRepository::at(repo_root),
        UnstageJob { path },
    ));
}

fn discard_request(
    trigger: On<UiEvent<GitDiscardRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let Some((repo_root, path)) =
        authority.discard_file(trigger.event().page, &request.path, &request.path_bytes)
    else {
        return;
    };
    commands.spawn((
        GitJob::new(trigger.event().page),
        GitRepository::at(repo_root),
        DiscardJob { path },
    ));
}

fn commit_request(
    trigger: On<UiEvent<GitCommitRequest>>,
    mut pages: Query<(&GitState, &mut GitPageControllerState)>,
    mut files: Query<&mut FileGit>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let path = if let Ok((state, mut controller)) = pages.get_mut(entity) {
        let root = (!state.snapshot.loading)
            .then(|| {
                state
                    .snapshot
                    .repository
                    .as_ref()
                    .map(|repository| PathBuf::from(&repository.repo_root))
            })
            .flatten();
        let Some(root) = root else {
            controller.commit_pending.clear();
            return;
        };
        if !controller.operations.commit {
            controller.commit_pending.clear();
            return;
        }
        root
    } else if let Ok(mut file) = files.get_mut(entity) {
        let Some(root) = super::super::status::FileGitOps(&file).repo_root() else {
            file.state.commit_pending.clear();
            return;
        };
        root
    } else {
        return;
    };
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(path.clone()),
        CommitJob {
            path,
            message: request.message.clone(),
        },
    ));
}

fn fetch_request(
    trigger: On<UiEvent<GitFetchRequest>>,
    mut pages: Query<&mut GitState>,
    files: Query<&FileGit>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let path = if let Ok(mut state) = pages.get_mut(entity) {
        let Some(repository) = state.snapshot.repository.as_ref() else {
            return;
        };
        let path = PathBuf::from(&repository.repo_root);
        state.snapshot.fetching = true;
        path
    } else {
        let Some(path) = files
            .get(entity)
            .ok()
            .and_then(|file| super::super::status::FileGitOps(file).repo_root())
        else {
            return;
        };
        path
    };
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(path.clone()),
        FetchJob { path },
    ));
}

fn pull_request(
    trigger: On<UiEvent<GitPullRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Some(path) = authority.root(entity) else {
        return;
    };
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(path.clone()),
        PullJob { path },
    ));
}

fn push_request(
    trigger: On<UiEvent<GitPushRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Some(path) = authority.root(entity) else {
        return;
    };
    if authority
        .page(entity)
        .is_some_and(|(_, controller)| !controller.operations.push)
    {
        return;
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(path.clone()),
        PushJob { path },
    ));
}

fn stage_all_request(
    trigger: On<UiEvent<GitStageAllRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Some(path) = authority.root(entity) else {
        return;
    };
    if authority
        .page(entity)
        .is_some_and(|(_, controller)| !controller.operations.stage_all)
    {
        return;
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(path.clone()),
        StageAllJob { path },
    ));
}

fn hunk_request(
    trigger: On<UiEvent<GitHunkRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let target = if request.accept {
        authority.stage_file(trigger.event().page, &request.path, &request.path_bytes)
    } else {
        authority.discard_file(trigger.event().page, &request.path, &request.path_bytes)
    };
    let Some((repo_root, path)) = target else {
        return;
    };
    commands.spawn((
        GitJob::new(trigger.event().page),
        GitRepository::at(repo_root),
        HunkJob {
            path,
            hunk: request.hunk,
            accept: request.accept,
        },
    ));
}
