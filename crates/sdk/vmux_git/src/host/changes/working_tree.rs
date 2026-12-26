use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    GitCommitRequest, GitDiscardRequest, GitFetchRequest, GitHunkRequest, GitPullRequest,
    GitPushRequest, GitStageAllRequest, GitStageRequest, GitUnstageRequest,
};
use crate::state::GitPageControllerState;

use super::super::controller::GitPageController;
use super::super::job::{
    CommitJob, DiscardJob, FetchJob, HunkJob, PullJob, PushJob, StageAllJob, StageJob, UnstageJob,
};
use super::super::job_runner::GitJob;
use super::super::repository::{GitRepository, RequestPath};
use super::super::state::GitState;
use super::super::status::FileGit;
use super::RepoEntryPath;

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

#[derive(SystemParam)]
struct WorkingTreeAuthority<'w, 's> {
    pages: Query<'w, 's, (&'static GitState, &'static GitPageControllerState)>,
    files: Query<'w, 's, &'static FileGit>,
    commands: Commands<'w, 's>,
}

impl WorkingTreeAuthority<'_, '_> {
    fn root(&self, entity: Entity) -> Option<PathBuf> {
        if let Ok((state, _)) = self.pages.get(entity) {
            if state.snapshot.loading {
                return None;
            }
            return state
                .snapshot
                .repository
                .as_ref()
                .map(|repository| PathBuf::from(&repository.repo_root));
        }
        let file = self.files.get(entity).ok()?;
        (!file.state.repo_root.is_empty()).then(|| PathBuf::from(&file.state.repo_root))
    }

    fn page(&self, entity: Entity) -> Option<(&GitState, &GitPageControllerState)> {
        let (state, controller) = self.pages.get(entity).ok()?;
        (!state.snapshot.loading).then_some((state, controller))
    }

    fn stage_file(
        &self,
        entity: Entity,
        display: &str,
        bytes: &[u8],
    ) -> Option<(PathBuf, PathBuf)> {
        self.resolve_file(
            entity,
            display,
            bytes,
            |entry| entry.staged || entry.unstaged,
            |controller| controller.operations.toggle_stage,
        )
    }

    fn discard_file(
        &self,
        entity: Entity,
        display: &str,
        bytes: &[u8],
    ) -> Option<(PathBuf, PathBuf)> {
        self.resolve_file(
            entity,
            display,
            bytes,
            |entry| entry.can_discard(),
            |controller| controller.operations.discard,
        )
    }

    fn resolve_file(
        &self,
        entity: Entity,
        display: &str,
        bytes: &[u8],
        entry_eligible: impl FnOnce(&crate::event::GitFileEntry) -> bool,
        selected_eligible: impl FnOnce(&GitPageControllerState) -> bool,
    ) -> Option<(PathBuf, PathBuf)> {
        let root = self.root(entity)?;
        let requested = RequestPath::new(display, bytes).resolve(&root);
        let path = RepoEntryPath(&root).resolve(&requested)?;
        if let Ok(file) = self.files.get(entity) {
            let file_path = RepoEntryPath(&root).resolve(Path::new(&file.state.path))?;
            return (file_path == path).then_some((root, path));
        }
        let (state, controller) = self.pages.get(entity).ok()?;
        let repository = state.snapshot.repository.as_ref()?;
        if let Some(entry) = repository.files.iter().find(|entry| {
            RepoEntryPath(&root)
                .resolve(&RequestPath::new(&entry.path, &entry.path_bytes).resolve(&root))
                .is_some_and(|candidate| candidate == path)
        }) {
            return entry_eligible(entry).then_some((root, path));
        }
        if !selected_eligible(controller) {
            return None;
        }
        let selected = !controller.selected_abs_path.is_empty()
            && RepoEntryPath(&root)
                .resolve(Path::new(&controller.selected_abs_path))
                .is_some_and(|candidate| candidate == path);
        selected.then_some((root, path))
    }
}

fn stage_request(trigger: On<UiEvent<GitStageRequest>>, mut authority: WorkingTreeAuthority) {
    let request = &trigger.event().payload;
    let Some((repo_root, path)) =
        authority.stage_file(trigger.event().page, &request.path, &request.path_bytes)
    else {
        return;
    };
    authority.commands.spawn((
        GitJob::new(trigger.event().page),
        GitRepository::at(repo_root),
        StageJob { path },
    ));
}

fn unstage_request(trigger: On<UiEvent<GitUnstageRequest>>, mut authority: WorkingTreeAuthority) {
    let request = &trigger.event().payload;
    let Some((repo_root, path)) =
        authority.stage_file(trigger.event().page, &request.path, &request.path_bytes)
    else {
        return;
    };
    authority.commands.spawn((
        GitJob::new(trigger.event().page),
        GitRepository::at(repo_root),
        UnstageJob { path },
    ));
}

fn discard_request(trigger: On<UiEvent<GitDiscardRequest>>, mut authority: WorkingTreeAuthority) {
    let request = &trigger.event().payload;
    let Some((repo_root, path)) =
        authority.discard_file(trigger.event().page, &request.path, &request.path_bytes)
    else {
        return;
    };
    authority.commands.spawn((
        GitJob::new(trigger.event().page),
        GitRepository::at(repo_root),
        DiscardJob { path },
    ));
}

fn commit_request(
    trigger: On<UiEvent<GitCommitRequest>>,
    mut pages: Query<GitPageController>,
    mut files: Query<&mut FileGit>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let path = if let Ok(mut page) = pages.get_mut(entity) {
        let root = (!page.state.snapshot.loading)
            .then(|| {
                page.state
                    .snapshot
                    .repository
                    .as_ref()
                    .map(|repository| PathBuf::from(&repository.repo_root))
            })
            .flatten();
        let Some(root) = root else {
            page.controller.commit_pending.clear();
            return;
        };
        if !page.controller.operations.commit {
            page.controller.commit_pending.clear();
            return;
        }
        root
    } else if let Ok(mut file) = files.get_mut(entity) {
        if file.state.repo_root.is_empty() {
            file.state.commit_pending.clear();
            return;
        }
        PathBuf::from(&file.state.repo_root)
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
        let Some(path) = files.get(entity).ok().and_then(|file| {
            (!file.state.repo_root.is_empty()).then(|| PathBuf::from(&file.state.repo_root))
        }) else {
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

fn pull_request(trigger: On<UiEvent<GitPullRequest>>, mut authority: WorkingTreeAuthority) {
    let entity = trigger.event().page;
    let Some(path) = authority.root(entity) else {
        return;
    };
    authority.commands.spawn((
        GitJob::new(entity),
        GitRepository::at(path.clone()),
        PullJob { path },
    ));
}

fn push_request(trigger: On<UiEvent<GitPushRequest>>, mut authority: WorkingTreeAuthority) {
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
    authority.commands.spawn((
        GitJob::new(entity),
        GitRepository::at(path.clone()),
        PushJob { path },
    ));
}

fn stage_all_request(
    trigger: On<UiEvent<GitStageAllRequest>>,
    mut authority: WorkingTreeAuthority,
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
    authority.commands.spawn((
        GitJob::new(entity),
        GitRepository::at(path.clone()),
        StageAllJob { path },
    ));
}

fn hunk_request(trigger: On<UiEvent<GitHunkRequest>>, mut authority: WorkingTreeAuthority) {
    let request = &trigger.event().payload;
    let target = if request.accept {
        authority.stage_file(trigger.event().page, &request.path, &request.path_bytes)
    } else {
        authority.discard_file(trigger.event().page, &request.path, &request.path_bytes)
    };
    let Some((repo_root, path)) = target else {
        return;
    };
    authority.commands.spawn((
        GitJob::new(trigger.event().page),
        GitRepository::at(repo_root),
        HunkJob {
            path,
            hunk: request.hunk,
            accept: request.accept,
        },
    ));
}
