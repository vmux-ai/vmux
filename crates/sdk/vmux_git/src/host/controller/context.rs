use std::path::Path;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::UiEvent;
use vmux_ecs::UiStateWrite;

use crate::event::{GitDirectoryOpenRequest, GitOperationError, GitRepositoryRequest};
use crate::state::{GitPageControllerState, GitRepositoryPicked, GitUiState, GitWorkspaceChanged};

use super::super::diff::{
    BranchDiffCursor, BranchDiffPriority, BranchDiffs, GitBranchFilesQuery, GitDiffQuery,
    PrefetchBudget,
};
use super::super::directory::GitDirectoryNavigation;
use super::super::job::{GitForegroundRead, RepositoryJob};
use super::super::job_runner::GitJob;
use super::super::read::{PageRepositorySource, RepositoryRequestIdentity, SourceIdentity};
use super::super::repository::RepositoryQuery;
use super::super::runtime::{GitRuntime, GitTask};
use super::super::state::{
    CachedGitPage, GitDiffRevealRanges, GitRepositoryLoadRevision, GitState, GitStates,
    RetainedPageData, RetainedPages,
};
use super::super::watch::GitWatch;
use super::{
    ControllerSet, GitCommitResultSequence, PendingBranchCheckout, SelectionRevealRevision,
};

pub(super) struct ContextPlugin;

impl Plugin for ContextPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(ui_state_write)
            .add_observer(repository_received)
            .add_observer(workspace_changed)
            .add_observer(directory_received)
            .add_systems(
                Update,
                (
                    start_repository_probes,
                    bevy_ecs::schedule::ApplyDeferred,
                    poll_repository_probes,
                    deliver_repository_probes,
                )
                    .chain()
                    .before(ControllerSet::Reconcile),
            );
    }
}

#[derive(Component)]
struct PendingRepositoryProbe {
    path: String,
    source: SourceIdentity,
    revision: u64,
}

#[derive(Component)]
pub(super) struct RepositoryProbe {
    pub(super) owner: Entity,
    pub(super) path: String,
    pub(super) revision: u64,
    pub(super) source: SourceIdentity,
}

#[derive(Component)]
pub(super) struct RepositoryProbeTask(pub(super) GitTask<bool>);

#[derive(Component)]
struct RepositoryPresence(bool);

fn ui_state_write(trigger: On<UiStateWrite<GitUiState>>, mut commands: Commands) {
    let webview = trigger.event().webview;
    let patch = &trigger.event().update;
    if let Some(context) = &patch.context {
        commands.trigger(RepositoryContextReceived {
            webview,
            working_directory: context.working_directory.clone(),
            page_url: context.page_url.clone(),
            source: SourceIdentity::capture(Path::new(&context.working_directory)),
        });
    }
    if let Some(GitRepositoryPicked { path }) = &patch.repository_picked
        && !path.is_empty()
    {
        commands.trigger(DirectoryReceived {
            webview,
            path: path.clone(),
        });
    }
    if let Some(workspace) = &patch.workspace {
        commands.trigger(WorkspaceReceived {
            webview,
            workspace: workspace.clone(),
        });
    }
}

#[derive(EntityEvent, Clone)]
struct WorkspaceReceived {
    #[event_target]
    webview: Entity,
    workspace: GitWorkspaceChanged,
}

fn workspace_changed(
    trigger: On<WorkspaceReceived>,
    mut pages: Query<(
        &mut GitPageControllerState,
        &mut GitDirectoryNavigation,
        &mut PendingBranchCheckout,
        &mut SelectionRevealRevision,
        &mut GitCommitResultSequence,
        &mut GitDiffRevealRanges,
    )>,
    mut states: GitStates,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    if !states.contains(webview) {
        let Ok(mut entity) = commands.get_entity(webview) else {
            return;
        };
        entity.try_insert(GitState::default());
        commands.trigger(trigger.event().clone());
        return;
    }
    let Ok((
        mut controller,
        mut directory,
        mut pending,
        mut revision,
        mut commit_result,
        mut revealed,
    )) = pages.get_mut(webview)
    else {
        return;
    };
    let GitWorkspaceChanged {
        path,
        branch,
        error,
    } = &trigger.event().workspace;
    if !error.is_empty() {
        states.apply_workspace_error(webview, error.clone());
        return;
    }
    if path.is_empty()
        || states.repository_loaded_at(webview, path)
        || states.repository_loading_at(webview, path)
    {
        return;
    }
    states.reset(webview, path.clone());
    commands.entity(webview).remove::<PageRepositorySource>();
    *controller = GitPageControllerState::for_repository(branch.clone());
    pending.0.clear();
    revision.0 = 0;
    commit_result.0 = 0;
    revealed.0.clear();
    *directory = GitDirectoryNavigation::default();
    commands.trigger(UiEvent {
        page: webview,
        payload: GitRepositoryRequest::project(path.clone(), String::new(), branch.clone()),
    });
}

#[derive(EntityEvent, Clone)]
struct RepositoryContextReceived {
    #[event_target]
    webview: Entity,
    working_directory: String,
    page_url: String,
    source: SourceIdentity,
}

fn repository_received(
    trigger: On<RepositoryContextReceived>,
    mut pages: Query<(
        &mut GitPageControllerState,
        &mut GitDirectoryNavigation,
        &mut PendingBranchCheckout,
        &mut SelectionRevealRevision,
        &mut GitCommitResultSequence,
        &mut GitDiffRevealRanges,
    )>,
    mut states: GitStates,
    mut cache: Query<RetainedPageData>,
    branch_diffs: BranchDiffs,
    mut watch: Option<NonSendMut<GitWatch>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let webview = request.webview;
    if !states.contains(webview) {
        let Ok(mut entity) = commands.get_entity(webview) else {
            return;
        };
        entity.try_insert(GitState::default());
        commands.trigger(request.clone());
        return;
    }
    let Ok((
        mut controller,
        mut directory,
        mut pending,
        mut revision,
        mut commit_result,
        mut revealed,
    )) = pages.get_mut(webview)
    else {
        return;
    };
    let path = &request.working_directory;
    let page_url = &request.page_url;
    if states.repository_loaded_at(webview, path) || states.repository_loading_at(webview, path) {
        if super::AppliedControllerUrl::from((&mut *controller, page_url.as_str())).0 {
            states.clear_diff(webview);
            commands.entity(webview).remove::<RepositoryDiffClear>();
        }
        return;
    }
    match RetainedPages(&mut cache).restore(path) {
        Some((cached_entity, mut cached, source, diff, branch_files)) => {
            let changed_selection =
                super::AppliedControllerUrl::from((&mut cached.controller, page_url.as_str())).0;
            if changed_selection {
                cached.snapshot.clear_diff();
            }
            let CachedGitPage {
                snapshot,
                controller: cached_controller,
                watch: cached_watch,
                ..
            } = cached;
            if !states.restore(webview, snapshot) {
                return;
            }
            *controller = cached_controller;
            let mut page = commands.entity(webview);
            if let Some(source) = source {
                page.insert(source);
            }
            if !changed_selection {
                if let Some(diff) = diff {
                    page.insert((diff, PrefetchBudget::default()));
                    branch_diffs.park_to(cached_entity, webview, &mut commands);
                }
                if let Some(branch_files) = branch_files {
                    commands.entity(webview).insert(branch_files);
                }
            }
            if let Some((workspace, refresh_revision)) = states.refresh_repository(webview) {
                if let (Some(watch), Some(subscription)) = (watch.as_deref_mut(), cached_watch) {
                    let _ = watch.subscribe_page(webview, Path::new(&workspace), subscription);
                }
                let path = Path::new(&workspace);
                commands.spawn((
                    GitJob::new(webview),
                    GitForegroundRead,
                    RepositoryRequestIdentity::capture(path),
                    RepositoryJob {
                        path: workspace.into(),
                        refresh_catalogs: true,
                        revision: refresh_revision,
                    },
                ));
            }
            commands.entity(webview).remove::<PendingRepositoryProbe>();
        }
        None => {
            states.reset(webview, path.clone());
            let Some(accepted_revision) = states.repository_load_revision(webview) else {
                return;
            };
            commands.entity(webview).remove::<PageRepositorySource>();
            *controller = GitPageControllerState::for_repository(String::new());
            let _ = super::AppliedControllerUrl::from((&mut *controller, page_url.as_str()));
            commands.entity(webview).insert(PendingRepositoryProbe {
                path: path.clone(),
                source: request.source.clone(),
                revision: accepted_revision,
            });
        }
    }
    pending.0.clear();
    revision.0 = 0;
    commit_result.0 = 0;
    revealed.0.clear();
    *directory = GitDirectoryNavigation::default();
}

type RepositoryDiffClear = (
    GitDiffQuery,
    GitBranchFilesQuery,
    BranchDiffCursor,
    BranchDiffPriority,
    PrefetchBudget,
);

#[derive(EntityEvent, Clone)]
struct DirectoryReceived {
    #[event_target]
    webview: Entity,
    path: String,
}

fn directory_received(
    trigger: On<DirectoryReceived>,
    states: GitStates,
    mut directories: Query<&mut GitDirectoryNavigation>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !states.contains(event.webview) {
        let Ok(mut entity) = commands.get_entity(event.webview) else {
            return;
        };
        entity.try_insert(GitState::default());
        commands.trigger(event.clone());
        return;
    }
    let Ok(mut directory) = directories.get_mut(event.webview) else {
        return;
    };
    *directory = GitDirectoryNavigation::default();
    commands.trigger(UiEvent {
        page: event.webview,
        payload: GitDirectoryOpenRequest {
            path: event.path.clone(),
        },
    });
}

fn start_repository_probes(
    pending: Query<(Entity, &PendingRepositoryProbe)>,
    mut states: GitStates,
    runtime: Res<GitRuntime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (owner, pending) in &pending {
        if !states.repository_requested_at(owner, Path::new(&pending.path), pending.revision) {
            commands.entity(owner).remove::<PendingRepositoryProbe>();
            continue;
        }
        let path = pending.path.clone();
        let source = pending.source.clone();
        if !source.matches(Path::new(&path)) {
            states.fail_repository(
                owner,
                &GitOperationError {
                    message: "Git repository source changed".into(),
                },
            );
            commands.entity(owner).remove::<PendingRepositoryProbe>();
            continue;
        }
        let probe_path = path.clone();
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || {
                RepositoryQuery(Path::new(&probe_path)).has_repository()
            })
            .ok()
        else {
            continue;
        };
        commands.entity(owner).remove::<PendingRepositoryProbe>();
        commands.spawn((
            Name::new("git.repository.probe"),
            RepositoryProbe {
                owner,
                path,
                revision: pending.revision,
                source,
            },
            RepositoryProbeTask(task),
        ));
    }
}

fn poll_repository_probes(
    mut probes: Query<(Entity, &RepositoryProbe, &mut RepositoryProbeTask)>,
    mut states: GitStates,
    mut commands: Commands,
) {
    for (entity, probe, mut task) in &mut probes {
        let current =
            states.repository_requested_at(probe.owner, Path::new(&probe.path), probe.revision);
        let valid = current && probe.source.matches(Path::new(&probe.path));
        if !valid {
            task.0.cancel();
        }
        if !task.0.is_finished() {
            continue;
        }
        if !valid {
            if current {
                states.fail_repository(
                    probe.owner,
                    &GitOperationError {
                        message: "Git repository source changed".into(),
                    },
                );
            }
            commands.entity(entity).despawn();
            continue;
        }
        match task.0.poll() {
            Some(Ok(present)) => {
                commands
                    .entity(entity)
                    .remove::<RepositoryProbeTask>()
                    .insert(RepositoryPresence(present));
            }
            _ => {
                states.fail_repository(
                    probe.owner,
                    &GitOperationError {
                        message: "Git repository probe worker failed".into(),
                    },
                );
                commands.entity(entity).despawn();
            }
        }
    }
}

fn deliver_repository_probes(
    probes: Query<(Entity, &RepositoryProbe, &RepositoryPresence)>,
    states: Query<(
        &GitState,
        &GitPageControllerState,
        &GitRepositoryLoadRevision,
    )>,
    mut commands: Commands,
) {
    for (entity, probe, present) in &probes {
        commands.entity(entity).despawn();
        let Ok((state, controller, revision)) = states.get(probe.owner) else {
            continue;
        };
        if state.snapshot.workspace != probe.path
            || revision.0 != probe.revision
            || !probe.source.matches(Path::new(&probe.path))
        {
            continue;
        }
        if present.0 {
            let selected_commit = super::CommitObjectId::from(controller.selected_commit.as_str())
                .0
                .then(|| controller.selected_commit.clone());
            commands.trigger(UiEvent {
                page: probe.owner,
                payload: GitRepositoryRequest::at(probe.path.clone()).with_commit(selected_commit),
            });
        } else {
            commands.trigger(UiEvent {
                page: probe.owner,
                payload: GitDirectoryOpenRequest {
                    path: probe.path.clone(),
                },
            });
        }
    }
}
