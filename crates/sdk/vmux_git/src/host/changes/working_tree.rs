use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    CommitRequest, DiscardRequest, FetchRequest, FileStatus, HunkRequest, PullRequest, PushRequest,
    StageAllRequest, StageRequest, UnstageRequest,
};
use crate::state::PageControllerState;

use super::super::controller::GitPageController;
use super::super::job::{
    CommitJob, DiscardJob, FetchJob, HunkJob, PullJob, PushJob, StageAllJob, StageJob, UnstageJob,
};
use super::super::job_runner::GitJob;
use super::super::repository::{Repository, RequestPath};
use super::super::state::GitState;
use super::super::status::FileGit;
use super::RepoEntryPath;

pub(super) struct WorkingTreeChangesPlugin;

impl Plugin for WorkingTreeChangesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            StageRequest,
            UnstageRequest,
            DiscardRequest,
            CommitRequest,
            FetchRequest,
            PullRequest,
            PushRequest,
            StageAllRequest,
            HunkRequest,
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

impl
    TryFrom<(
        Entity,
        &Query<'_, '_, (&GitState, &PageControllerState)>,
        &Query<'_, '_, &FileGit>,
    )> for Repository
{
    type Error = ();

    fn try_from(
        (entity, pages, files): (
            Entity,
            &Query<'_, '_, (&GitState, &PageControllerState)>,
            &Query<'_, '_, &FileGit>,
        ),
    ) -> Result<Self, Self::Error> {
        if let Ok((state, _)) = pages.get(entity) {
            if state.snapshot.loading {
                return Err(());
            }
            return state
                .snapshot
                .repository
                .as_ref()
                .map(|repository| Self::from(PathBuf::from(&repository.repo_root)))
                .ok_or(());
        }
        let file = files.get(entity).map_err(|_| ())?;
        if file.state.repo_root.is_empty() {
            return Err(());
        }
        Ok(Self::from(PathBuf::from(&file.state.repo_root)))
    }
}

struct SpawnWorkingTreeFileJob<F> {
    entity: Entity,
    display: String,
    bytes: Vec<u8>,
    discard: bool,
    build: F,
}

impl<B, F> Command for SpawnWorkingTreeFileJob<F>
where
    B: Bundle,
    F: FnOnce(PathBuf) -> B + Send + 'static,
{
    type Out = ();

    fn apply(self, world: &mut World) {
        let root = if let Some(state) = world.get::<GitState>(self.entity) {
            if state.snapshot.loading {
                return;
            }
            let Some(repository) = state.snapshot.repository.as_ref() else {
                return;
            };
            PathBuf::from(&repository.repo_root)
        } else if let Some(file) = world.get::<FileGit>(self.entity) {
            if file.state.repo_root.is_empty() {
                return;
            }
            PathBuf::from(&file.state.repo_root)
        } else {
            return;
        };
        let requested =
            RequestPath::from((root.as_path(), self.display.as_str(), self.bytes.as_slice())).0;
        let Ok(RepoEntryPath(path)) =
            RepoEntryPath::try_from((root.as_path(), requested.as_path()))
        else {
            return;
        };
        let eligible = if let Some(file) = world.get::<FileGit>(self.entity) {
            RepoEntryPath::try_from((root.as_path(), Path::new(&file.state.path)))
                .is_ok_and(|file_path| file_path.0 == path)
        } else {
            let Some(state) = world.get::<GitState>(self.entity) else {
                return;
            };
            let Some(controller) = world.get::<PageControllerState>(self.entity) else {
                return;
            };
            let Some(repository) = state.snapshot.repository.as_ref() else {
                return;
            };
            if let Some(entry) = repository.files.iter().find(|entry| {
                let candidate = RequestPath::from((
                    root.as_path(),
                    entry.path.as_str(),
                    entry.path_bytes.as_slice(),
                ))
                .0;
                RepoEntryPath::try_from((root.as_path(), candidate.as_path()))
                    .is_ok_and(|candidate| candidate.0 == path)
            }) {
                if self.discard {
                    entry.unstaged && entry.status != FileStatus::Untracked
                } else {
                    entry.staged || entry.unstaged
                }
            } else {
                let selected_eligible = if self.discard {
                    controller.operations.discard
                } else {
                    controller.operations.toggle_stage
                };
                selected_eligible
                    && !controller.selected_abs_path.is_empty()
                    && RepoEntryPath::try_from((
                        root.as_path(),
                        Path::new(&controller.selected_abs_path),
                    ))
                    .is_ok_and(|candidate| candidate.0 == path)
            }
        };
        if !eligible {
            return;
        }
        world.spawn((
            GitJob {
                webview: self.entity,
            },
            Repository::from(root),
            (self.build)(path),
        ));
    }
}

fn stage_request(trigger: On<UiEvent<StageRequest>>, mut commands: Commands) {
    let request = &trigger.event().payload;
    commands.queue(SpawnWorkingTreeFileJob {
        entity: trigger.event().page,
        display: request.path.clone(),
        bytes: request.path_bytes.clone(),
        discard: false,
        build: |path| StageJob { path },
    });
}

fn unstage_request(trigger: On<UiEvent<UnstageRequest>>, mut commands: Commands) {
    let request = &trigger.event().payload;
    commands.queue(SpawnWorkingTreeFileJob {
        entity: trigger.event().page,
        display: request.path.clone(),
        bytes: request.path_bytes.clone(),
        discard: false,
        build: |path| UnstageJob { path },
    });
}

fn discard_request(trigger: On<UiEvent<DiscardRequest>>, mut commands: Commands) {
    let request = &trigger.event().payload;
    commands.queue(SpawnWorkingTreeFileJob {
        entity: trigger.event().page,
        display: request.path.clone(),
        bytes: request.path_bytes.clone(),
        discard: true,
        build: |path| DiscardJob { path },
    });
}

fn commit_request(
    trigger: On<UiEvent<CommitRequest>>,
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
        GitJob { webview: entity },
        Repository::from(path.clone()),
        CommitJob {
            path,
            message: request.message.clone(),
        },
    ));
}

fn fetch_request(
    trigger: On<UiEvent<FetchRequest>>,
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
        GitJob { webview: entity },
        Repository::from(path.clone()),
        FetchJob { path },
    ));
}

fn pull_request(
    trigger: On<UiEvent<PullRequest>>,
    pages: Query<(&GitState, &PageControllerState)>,
    files: Query<&FileGit>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(repository) = Repository::try_from((entity, &pages, &files)) else {
        return;
    };
    let path = repository.0.clone();
    commands.spawn((GitJob { webview: entity }, repository, PullJob { path }));
}

fn push_request(
    trigger: On<UiEvent<PushRequest>>,
    pages: Query<(&GitState, &PageControllerState)>,
    files: Query<&FileGit>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(repository) = Repository::try_from((entity, &pages, &files)) else {
        return;
    };
    if pages
        .get(entity)
        .is_ok_and(|(state, controller)| !state.snapshot.loading && !controller.operations.push)
    {
        return;
    }
    let path = repository.0.clone();
    commands.spawn((GitJob { webview: entity }, repository, PushJob { path }));
}

fn stage_all_request(
    trigger: On<UiEvent<StageAllRequest>>,
    pages: Query<(&GitState, &PageControllerState)>,
    files: Query<&FileGit>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(repository) = Repository::try_from((entity, &pages, &files)) else {
        return;
    };
    if pages.get(entity).is_ok_and(|(state, controller)| {
        !state.snapshot.loading && !controller.operations.stage_all
    }) {
        return;
    }
    let path = repository.0.clone();
    commands.spawn((GitJob { webview: entity }, repository, StageAllJob { path }));
}

fn hunk_request(trigger: On<UiEvent<HunkRequest>>, mut commands: Commands) {
    let request = &trigger.event().payload;
    let hunk = request.hunk;
    let accept = request.accept;
    commands.queue(SpawnWorkingTreeFileJob {
        entity: trigger.event().page,
        display: request.path.clone(),
        bytes: request.path_bytes.clone(),
        discard: !accept,
        build: move |path| HunkJob { path, hunk, accept },
    });
}
