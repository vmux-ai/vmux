use std::path::Path;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_ecs::UiEvent;
use vmux_ecs::UiStateWrite;

use crate::event::{DirectoryOpenRequest, GitOperationError, RepositoryRequest};
use crate::state::{PageControllerState, RepositoryPicked, RepositoryUiState, WorkspaceChanged};

use super::super::diff::{
    BranchDiffCursor, BranchDiffPriority, GitBranchFilesQuery, GitDiffQuery, ParkBranchDiff,
    PrefetchBudget,
};
use super::super::directory::GitDirectoryNavigation;
use super::super::job::{GitForegroundRead, RepositoryJob};
use super::super::job_runner::GitJob;
use super::super::read::{PageRepositorySource, RepositoryRequestIdentity, SourceIdentity};
use super::super::repository::RepositoryQuery;
use super::super::runtime::{GitTask, Runtime};
use super::super::state::{
    GitDiffRevealRanges, GitRepositoryLoadRevision, GitState, RepositoryFailed, RepositoryLoadedAt,
    RepositoryLoadingAt, RepositoryRequestedAt, RepositoryReset, RetainedPageData, RetainedPages,
    WorkspaceErrorApplied,
};
use super::super::watch::{GitSubscriptionKind, GitWatch, SubscribedRepoRoot};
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
                    ApplyDeferred,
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

fn ui_state_write(trigger: On<UiStateWrite<RepositoryUiState>>, mut commands: Commands) {
    let webview = trigger.event().webview;
    let patch = &trigger.event().update;
    if let Some(context) = &patch.context {
        commands.trigger(RepositoryContextReceived {
            webview,
            working_directory: context.working_directory.clone(),
            page_url: context.page_url.clone(),
            source: SourceIdentity::from(Path::new(&context.working_directory)),
        });
    }
    if let Some(RepositoryPicked { path }) = &patch.repository_picked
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
    workspace: WorkspaceChanged,
}

#[derive(QueryData)]
#[query_data(mutable)]
struct ContextPage {
    state: &'static mut GitState,
    load_revision: &'static mut GitRepositoryLoadRevision,
    source: Option<&'static PageRepositorySource>,
    controller: &'static mut PageControllerState,
    directory: &'static mut GitDirectoryNavigation,
    pending: &'static mut PendingBranchCheckout,
    revision: &'static mut SelectionRevealRevision,
    commit_result: &'static mut GitCommitResultSequence,
    revealed: &'static mut GitDiffRevealRanges,
}

fn workspace_changed(
    trigger: On<WorkspaceReceived>,
    mut pages: Query<ContextPage>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Ok(mut page) = pages.get_mut(webview) else {
        let Ok(mut entity) = commands.get_entity(webview) else {
            return;
        };
        entity.try_insert(GitState::default());
        commands.trigger(trigger.event().clone());
        return;
    };
    let WorkspaceChanged {
        path,
        branch,
        error,
    } = &trigger.event().workspace;
    if !error.is_empty() {
        let _ = WorkspaceErrorApplied::from((&mut *page.state, error.clone()));
        return;
    }
    if path.is_empty()
        || RepositoryLoadedAt::from((&*page.state, page.source, path.as_str())).0
        || RepositoryLoadingAt::from((&*page.state, path.as_str())).0
    {
        return;
    }
    let _ = RepositoryReset::from((&mut *page.state, &mut *page.load_revision, path.clone()));
    commands.entity(webview).remove::<PageRepositorySource>();
    *page.controller = PageControllerState {
        selected_branch: branch.clone(),
        ..Default::default()
    };
    page.pending.0.clear();
    page.revision.0 = 0;
    page.commit_result.0 = 0;
    page.revealed.0.clear();
    *page.directory = GitDirectoryNavigation::default();
    commands.trigger(UiEvent {
        page: webview,
        payload: RepositoryRequest::project(path.clone(), String::new(), branch.clone()),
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
    mut pages: Query<ContextPage>,
    mut cache: Query<RetainedPageData>,
    mut watch: Option<NonSendMut<GitWatch>>,
    routes: Query<&crate::RouteCodec>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let webview = request.webview;
    let Ok(mut page) = pages.get_mut(webview) else {
        if let Ok(mut entity) = commands.get_entity(webview) {
            entity.try_insert(GitState::default());
            commands.trigger(request.clone());
        }
        return;
    };
    let routes = routes.iter().next().copied().unwrap_or_default();
    let (path, page_url) = (&request.working_directory, request.page_url.as_str());
    let reset_diff = |s: &mut crate::state::PageSnapshot| {
        s.diff_viewport = None;
        s.diff_rows.clear();
        s.diff_loading = true;
        s.branch_files.clear();
        s.branch_diff_paths.clear();
        s.branch_files_reference.clear();
        s.branch_files_total = 0;
        s.branch_files_loading = true;
    };
    if RepositoryLoadedAt::from((&*page.state, page.source, path.as_str())).0
        || RepositoryLoadingAt::from((&*page.state, path.as_str())).0
    {
        if super::AppliedControllerUrl::from((&mut *page.controller, page_url, routes)).0 {
            reset_diff(&mut page.state.snapshot);
            commands.entity(webview).remove::<RepositoryDiffClear>();
        }
        return;
    }
    match RetainedPages(&mut cache).restore(path) {
        Some((cached_entity, mut cached, source, diff, branch_files)) => {
            let changed =
                super::AppliedControllerUrl::from((&mut cached.controller, page_url, routes)).0;
            if changed {
                reset_diff(&mut cached.snapshot);
            }
            page.state.snapshot = cached.snapshot;
            page.load_revision.0 = page.load_revision.0.wrapping_add(1).max(1);
            *page.controller = cached.controller;
            let mut entity = commands.entity(webview);
            entity.remove::<PendingRepositoryProbe>();
            if let Some(source) = source {
                entity.insert(source);
            }
            if !changed {
                if let Some(branch_files) = branch_files {
                    entity.insert(branch_files);
                }
                if let Some(diff) = diff {
                    entity.insert((diff, PrefetchBudget::default()));
                    commands.queue(ParkBranchDiff {
                        from: cached_entity,
                        to: webview,
                    });
                }
            }
            let workspace = page.state.snapshot.workspace.clone();
            if !workspace.is_empty() {
                let revision = page.load_revision.0.wrapping_add(1).max(1);
                page.load_revision.0 = revision;
                if let (Some(w), Some(sub)) = (watch.as_deref_mut(), cached.watch) {
                    let kind = GitSubscriptionKind::Page;
                    let _ =
                        SubscribedRepoRoot::from((w, webview, Path::new(&workspace), kind, sub));
                }
                let identity = RepositoryRequestIdentity::from(Path::new(&workspace));
                let job = RepositoryJob {
                    path: workspace.into(),
                    refresh_catalogs: true,
                    revision,
                };
                commands.spawn((GitJob::new(webview), GitForegroundRead, identity, job));
            }
        }
        None => {
            let _ =
                RepositoryReset::from((&mut *page.state, &mut *page.load_revision, path.clone()));
            *page.controller = PageControllerState::default();
            let _ = super::AppliedControllerUrl::from((&mut *page.controller, page_url, routes));
            commands
                .entity(webview)
                .remove::<PageRepositorySource>()
                .insert(PendingRepositoryProbe {
                    path: path.clone(),
                    source: request.source.clone(),
                    revision: page.load_revision.0,
                });
        }
    }
    page.pending.0.clear();
    page.revision.0 = 0;
    page.commit_result.0 = 0;
    page.revealed.0.clear();
    *page.directory = GitDirectoryNavigation::default();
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
    states: Query<(), With<GitState>>,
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
        payload: DirectoryOpenRequest {
            path: event.path.clone(),
        },
    });
}

fn start_repository_probes(
    pending: Query<(Entity, &PendingRepositoryProbe)>,
    mut states: Query<(&mut GitState, &GitRepositoryLoadRevision)>,
    runtime: Res<Runtime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (owner, pending) in &pending {
        let Ok((mut state, load_revision)) = states.get_mut(owner) else {
            commands.entity(owner).remove::<PendingRepositoryProbe>();
            continue;
        };
        if !RepositoryRequestedAt::from((
            &*state,
            load_revision,
            Path::new(&pending.path),
            pending.revision,
        ))
        .0
        {
            commands.entity(owner).remove::<PendingRepositoryProbe>();
            continue;
        }
        let path = pending.path.clone();
        let source = pending.source.clone();
        if source != *Path::new(&path) {
            let _ = RepositoryFailed::from((
                &mut *state,
                &GitOperationError {
                    message: "Git repository source changed".into(),
                },
            ));
            commands.entity(owner).remove::<PendingRepositoryProbe>();
            continue;
        }
        let probe_path = path.clone();
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || {
                bool::from(RepositoryQuery(Path::new(&probe_path)))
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
    mut states: Query<(&mut GitState, &GitRepositoryLoadRevision)>,
    mut commands: Commands,
) {
    for (entity, probe, mut task) in &mut probes {
        let current = states.get(probe.owner).is_ok_and(|(state, load_revision)| {
            RepositoryRequestedAt::from((
                state,
                load_revision,
                Path::new(&probe.path),
                probe.revision,
            ))
            .0
        });
        let valid = current && probe.source == *Path::new(&probe.path);
        if !valid {
            task.0.cancel();
        }
        if !task.0.is_finished() {
            continue;
        }
        if !valid {
            if current && let Ok((mut state, _)) = states.get_mut(probe.owner) {
                let _ = RepositoryFailed::from((
                    &mut *state,
                    &GitOperationError {
                        message: "Git repository source changed".into(),
                    },
                ));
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
                if let Ok((mut state, _)) = states.get_mut(probe.owner) {
                    let _ = RepositoryFailed::from((
                        &mut *state,
                        &GitOperationError {
                            message: "Git repository probe worker failed".into(),
                        },
                    ));
                }
                commands.entity(entity).despawn();
            }
        }
    }
}

fn deliver_repository_probes(
    probes: Query<(Entity, &RepositoryProbe, &RepositoryPresence)>,
    states: Query<(&GitState, &PageControllerState, &GitRepositoryLoadRevision)>,
    mut commands: Commands,
) {
    for (entity, probe, present) in &probes {
        commands.entity(entity).despawn();
        let Ok((state, controller, revision)) = states.get(probe.owner) else {
            continue;
        };
        if state.snapshot.workspace != probe.path
            || revision.0 != probe.revision
            || probe.source != *Path::new(&probe.path)
        {
            continue;
        }
        if present.0 {
            let selected_commit = super::CommitObjectId::from(controller.selected_commit.as_str())
                .0
                .then(|| controller.selected_commit.clone());
            commands.trigger(UiEvent {
                page: probe.owner,
                payload: RepositoryRequest::at(probe.path.clone()).with_commit(selected_commit),
            });
        } else {
            commands.trigger(UiEvent {
                page: probe.owner,
                payload: DirectoryOpenRequest {
                    path: probe.path.clone(),
                },
            });
        }
    }
}
