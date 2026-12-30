use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_ecs::{UiEvent, UiPlugin};
use vmux_path::PathIdentity;

use crate::event::{
    DiffRevealRequest, GitDiffRow, GitDiffViewport, RepositoryRequest, RepositorySnapshot,
};
pub(in crate::host) use crate::file_git::GitDiffRevealRanges;
use crate::state::{
    CheckedOutBranch, DiffRowsPatch, DirectoryState, PageControllerState, PageSnapshot,
    RepositoryName, RepositoryPath, RepositoryUiState,
};

use super::super::controller::{
    AppliedUrlCommit, ControllerSet, GitCommitResultSequence, PendingBranchCheckout,
};
use super::super::diff::{
    BranchDiffCursor, BranchDiffPriority, GitBranchFilesQuery, GitDiffQuery, PendingGitDiff,
    PendingGitDiffSeek, PrefetchBudget,
};
use super::super::directory::GitDirectoryNavigation;
use super::super::job::{GitForegroundRead, RepositoryJob};
use super::super::job_runner::{CancelQueuedGitJobs, GitJob, RepositoryOutput};
use super::super::read::{
    PageRepositorySource, RepositoryAlias, RepositoryRead, RepositoryRequestIdentity,
};
use super::super::watch::{GitWatch, WatchDirty};
use super::{GitState, RepositoryLoadingRequest, RepositoryStarted};

const MAX_REVEAL_RANGES: usize = 256;

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<RepositoryRequest>())
            .add_observer(page_ready)
            .add_observer(repository_request)
            .add_systems(
                Update,
                (
                    cleanup_inactive_views,
                    project_diff,
                    sync_selection,
                    publish,
                )
                    .chain()
                    .after(ControllerSet::Operations),
            );
    }
}

#[derive(Component, Default)]
pub(in crate::host) struct GitCatalogRevision {
    pub(in crate::host) sequence: u64,
}

#[derive(Component, Default)]
pub(in crate::host) struct GitRepositoryLoadRevision(pub(in crate::host) u64);

#[derive(Component, Default)]
pub(in crate::host) struct GitRepositoryRevision(pub(in crate::host) u64);

impl
    TryFrom<(
        &GitDiffRevealRanges,
        Option<&GitDiffViewport>,
        &[GitDiffRow],
        &DiffRevealRequest,
    )> for GitDiffRevealRanges
{
    type Error = ();

    fn try_from(
        (current, viewport, rows, request): (
            &GitDiffRevealRanges,
            Option<&GitDiffViewport>,
            &[GitDiffRow],
            &DiffRevealRequest,
        ),
    ) -> Result<Self, Self::Error> {
        let viewport = viewport.ok_or(())?;
        if request.generation != viewport.generation || request.revision != viewport.revision {
            return Err(());
        }
        let limit = viewport.lines.len();
        let start = (request.start as usize).min(limit);
        let end = (request.end as usize).min(limit);
        if start >= end
            || !rows.iter().any(|row| {
                matches!(
                    row,
                    GitDiffRow::Gap {
                        start: gap_start,
                        end: gap_end,
                        ..
                    } if start >= *gap_start as usize && end <= *gap_end as usize
                )
            })
        {
            return Err(());
        }
        let mut ranges = current.0.clone();
        ranges.push((start, end));
        ranges.sort_unstable();
        let mut merged = Vec::with_capacity(ranges.len());
        for (start, end) in ranges {
            if let Some((_, previous_end)) = merged.last_mut()
                && start <= *previous_end
            {
                *previous_end = (*previous_end).max(end);
                continue;
            }
            merged.push((start, end));
        }
        if merged == current.0 || merged.len() > MAX_REVEAL_RANGES {
            return Err(());
        }
        Ok(Self(merged))
    }
}

#[derive(Component, Default, PartialEq, Eq)]
pub(in crate::host) struct GitDiffProjectionState {
    generation: u64,
    lines: usize,
    revealed: Vec<(usize, usize)>,
}

impl From<(&PageSnapshot, &[(usize, usize)])> for GitDiffProjectionState {
    fn from((snapshot, revealed): (&PageSnapshot, &[(usize, usize)])) -> Self {
        let generation = snapshot
            .diff_viewport
            .as_ref()
            .map(|viewport| viewport.generation)
            .unwrap_or_default();
        let lines = snapshot
            .diff_viewport
            .as_ref()
            .map(|viewport| viewport.lines.len())
            .unwrap_or_default();
        Self {
            generation,
            lines,
            revealed: revealed.to_vec(),
        }
    }
}

fn project_diff(
    mut pages: Query<(
        Entity,
        &mut GitState,
        Ref<GitDiffRevealRanges>,
        &mut GitDiffProjectionState,
    )>,
    mut ui_state: vmux_ecs::UiStateWriter<RepositoryUiState>,
) {
    for (entity, mut state, revealed, mut projection) in &mut pages {
        if !state.is_changed() && !revealed.is_changed() {
            continue;
        }
        let next = GitDiffProjectionState::from((&state.snapshot, revealed.0.as_slice()));
        if *projection == next {
            continue;
        }
        let snapshot = &mut state.bypass_change_detection().snapshot;
        snapshot.diff_rows = snapshot
            .diff_viewport
            .as_ref()
            .map(|viewport| {
                DiffRowsPatch::from((
                    viewport.lines.as_slice(),
                    revealed.0.as_slice(),
                    PageSnapshot::DIFF_CONTEXT_LINES,
                    0,
                ))
                .rows
            })
            .unwrap_or_default();
        *projection = next;
        if let Some(viewport) = state.snapshot.diff_viewport.as_ref() {
            ui_state.push(
                entity,
                DiffRowsPatch {
                    generation: viewport.generation,
                    revision: viewport.revision,
                    rows: state.snapshot.diff_rows.clone(),
                },
            );
        }
    }
}

fn page_ready(
    trigger: On<vmux_ecs::UiPageReady>,
    pages: Query<&vmux_ecs::PageMetadata>,
    states: Query<&GitState>,
    routes: Query<&crate::RouteCodec>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(page) = pages.get(entity) else {
        return;
    };
    let routes = routes.iter().next().copied().unwrap_or_default();
    if !crate::AttachedRouteMatch::from((routes, page.url.as_str())).0 {
        return;
    }
    if let Ok(state) = states.get(entity) {
        commands.trigger(vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(
            entity,
            &state.snapshot,
        ));
        return;
    }
    commands.entity(entity).insert(GitState::default());
}

fn cleanup_inactive_views(
    pages: Query<
        (Entity, &vmux_ecs::PageMetadata),
        (With<GitState>, Changed<vmux_ecs::PageMetadata>),
    >,
    routes: Query<&crate::RouteCodec>,
    mut commands: Commands,
) {
    let routes = routes.iter().next().copied().unwrap_or_default();
    for (entity, page) in &pages {
        if !crate::AttachedRouteMatch::from((routes, page.url.as_str())).0 {
            commands
                .entity(entity)
                .remove::<(GitState, RepositoryPath, RepositoryName, CheckedOutBranch)>();
        }
    }
}

fn sync_selection(
    pages: Query<
        (
            Entity,
            &GitState,
            Ref<GitRepositoryRevision>,
            Option<&RepositoryPath>,
            Option<&RepositoryName>,
            Option<&CheckedOutBranch>,
        ),
        Or<(Changed<GitState>, Changed<GitRepositoryRevision>)>,
    >,
    mut commands: Commands,
) {
    for (entity, state, _, current_path, current_name, current_branch) in &pages {
        let Some(repository) = state.snapshot.repository.as_ref() else {
            if current_path.is_some() || current_name.is_some() || current_branch.is_some() {
                commands
                    .entity(entity)
                    .remove::<(RepositoryPath, RepositoryName, CheckedOutBranch)>();
            }
            continue;
        };
        let branch = repository.branch.clone();
        let mut page = commands.entity(entity);
        if current_path.map(|path| path.0.as_str()) != Some(repository.repo_root.as_str()) {
            page.insert(RepositoryPath(repository.repo_root.clone()));
        }
        if current_name.map(|name| name.0.as_str()) != Some(repository.repo_name.as_str()) {
            page.insert(RepositoryName(repository.repo_name.clone()));
        }
        if current_branch.map(|current| current.0.as_str()) != Some(branch.as_str()) {
            page.insert(CheckedOutBranch(branch));
        }
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct RepositoryRequestPage {
    state: &'static mut GitState,
    load_revision: &'static mut GitRepositoryLoadRevision,
    controller: Option<&'static mut PageControllerState>,
    pending_branch: Option<&'static mut PendingBranchCheckout>,
    commit_result: Option<&'static mut GitCommitResultSequence>,
    revealed: Option<&'static mut GitDiffRevealRanges>,
    diff_query: Option<&'static mut GitDiffQuery>,
    branch_query: Option<&'static mut GitBranchFilesQuery>,
}

impl
    TryFrom<(
        &Query<'_, '_, &RepositoryAlias>,
        &Query<'_, '_, (&RepositoryRead, &RepositoryOutput)>,
        &Path,
    )> for RepositorySnapshot
{
    type Error = ();

    fn try_from(
        (aliases, reads, path): (
            &Query<'_, '_, &RepositoryAlias>,
            &Query<'_, '_, (&RepositoryRead, &RepositoryOutput)>,
            &Path,
        ),
    ) -> Result<Self, Self::Error> {
        let requested = PathBuf::from(PathIdentity::lexical(path));
        let mut latest = None;
        for alias in aliases {
            if alias.requested != requested || alias.source != *path {
                continue;
            }
            let Ok((read, output)) = reads.get(alias.read) else {
                continue;
            };
            if read.source != *read.source.as_ref() {
                continue;
            }
            let Ok(summary) = &output.0 else {
                continue;
            };
            if latest.is_none_or(|(started, _)| read.started > started) {
                latest = Some((read.started, summary));
            }
        }
        for (read, output) in reads {
            if read.source != *path {
                continue;
            }
            let Ok(summary) = &output.0 else {
                continue;
            };
            if latest.is_none_or(|(started, _)| read.started > started) {
                latest = Some((read.started, summary));
            }
        }
        let mut snapshot = latest.ok_or(())?.1.snapshot.clone();
        snapshot.path = path.to_string_lossy().into_owned();
        Ok(snapshot)
    }
}

fn repository_request(
    trigger: On<UiEvent<RepositoryRequest>>,
    mut pages: Query<RepositoryRequestPage>,
    aliases: Query<&RepositoryAlias>,
    reads: Query<(&RepositoryRead, &RepositoryOutput)>,
    watch: Option<NonSendMut<GitWatch>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let request = &trigger.event().payload;
    let Ok(mut page) = pages.get_mut(webview) else {
        return;
    };
    if RepositoryLoadingRequest::from((&*page.state, request)).0 {
        return;
    }
    let path: PathBuf = request.path.clone().into();
    let cached = RepositorySnapshot::try_from((&aliases, &reads, path.as_path())).ok();
    let Some(revision) =
        RepositoryStarted::from((&mut *page.state, &mut *page.load_revision, request)).0
    else {
        return;
    };
    if let Some(cached) = cached {
        page.state.snapshot.repository = Some(cached);
        page.state.snapshot.loading = true;
        page.state.snapshot.message.clear();
    }
    if let (Some(mut controller), Some(mut pending), Some(mut result), Some(mut revealed)) = (
        page.controller,
        page.pending_branch,
        page.commit_result,
        page.revealed,
    ) {
        let previous_panel = controller.focused_panel;
        *controller = PageControllerState {
            selected_branch: request.branch.clone(),
            ..Default::default()
        };
        controller.focused_panel = previous_panel;
        let _ = AppliedUrlCommit::from((
            &mut *controller,
            (!request.commit.is_empty()).then(|| request.commit.clone()),
        ));
        pending.0.clear();
        result.0 = 0;
        revealed.0.clear();
    }
    if let Some(mut query) = page.diff_query {
        query.generation = query.generation.wrapping_add(1).max(1);
        query.cached_source = None;
        query.loading = false;
    }
    if let Some(mut query) = page.branch_query {
        query.generation = query.generation.wrapping_add(1).max(1);
        query.ready = false;
    }
    commands.entity(webview).remove::<(
        PendingGitDiff,
        PendingGitDiffSeek,
        BranchDiffCursor,
        BranchDiffPriority,
        PrefetchBudget,
        PageRepositorySource,
    )>();
    commands.queue(CancelQueuedGitJobs::<GitJob>::from(webview));
    if let Some(mut watch) = watch {
        let _ = WatchDirty::from((&mut *watch, webview));
    }
    commands.spawn((
        GitJob::new(webview),
        GitForegroundRead,
        RepositoryRequestIdentity::from(path.as_path()),
        RepositoryJob {
            path,
            refresh_catalogs: true,
            revision,
        },
    ));
}

fn publish(
    views: Query<(
        Entity,
        Ref<GitState>,
        Ref<PageControllerState>,
        Ref<GitDirectoryNavigation>,
    )>,
    mut commands: Commands,
) {
    for (entity, view, controller, directory) in &views {
        if view.is_changed() {
            commands.trigger(vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(
                entity,
                &view.snapshot,
            ));
        }
        if controller.is_changed() {
            commands.trigger(vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(
                entity,
                &*controller,
            ));
        }
        if directory.is_changed() {
            commands.trigger(vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(
                entity,
                &DirectoryState::from(&*directory),
            ));
        }
    }
}

#[cfg(test)]
mod tests;
