use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    GitCatalog, GitDiffRevealRequest, GitDiffRow, GitDiffViewport, GitRepositoryRequest,
};
use crate::state::{
    CheckedOutBranch, GitDiffRowsPatch, GitPageControllerState, GitPageSnapshot, GitUiState,
    RepositoryName, RepositoryPath,
};

use super::super::controller::{ControllerSet, GitCommitResultSequence, PendingBranchCheckout};
use super::super::diff::{
    BranchDiffCursor, BranchDiffPriority, GitBranchFilesQuery, GitBranchFilesQueryMut,
    GitDiffQuery, GitDiffQueryMut, PendingGitDiff, PendingGitDiffSeek, PrefetchBudget,
};
use super::super::directory::GitDirectoryNavigation;
use super::super::job::{GitForegroundRead, RepositoryJob};
use super::super::job_runner::{GitJob, QueuedGitJobs};
use super::super::read::{PageRepositorySource, Repositories, RepositoryRequestIdentity};
use super::super::watch::GitWatch;
use super::{GitState, GitStates};

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<GitRepositoryRequest>())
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
    sequence: u64,
    active: [u64; 5],
}

pub(in crate::host) struct GitCatalogRevisionOps<'a>(pub(in crate::host) &'a GitCatalogRevision);

impl GitCatalogRevisionOps<'_> {
    pub(in crate::host) fn accepts(&self, catalog: GitCatalog, generation: u64) -> bool {
        self.0.active[Self::index(catalog)] == generation
    }

    fn index(catalog: GitCatalog) -> usize {
        match catalog {
            GitCatalog::LocalBranches => 0,
            GitCatalog::RemoteBranches => 1,
            GitCatalog::Tags => 2,
            GitCatalog::Commits => 3,
            GitCatalog::Stashes => 4,
        }
    }
}

pub(in crate::host) struct GitCatalogRevisionMut<'a>(
    pub(in crate::host) &'a mut GitCatalogRevision,
);

impl GitCatalogRevisionMut<'_> {
    pub(in crate::host) fn advance(&mut self) {
        self.0.sequence = self.0.sequence.wrapping_add(1).max(1);
    }

    pub(in crate::host) fn start(&mut self, catalog: GitCatalog) -> u64 {
        self.advance();
        let generation = self.0.sequence;
        self.0.active[GitCatalogRevisionOps::index(catalog)] = generation;
        generation
    }

    pub(in crate::host) fn finish(&mut self, catalog: GitCatalog, generation: u64) -> bool {
        let active = &mut self.0.active[GitCatalogRevisionOps::index(catalog)];
        if *active != generation {
            return false;
        }
        *active = 0;
        self.advance();
        true
    }
}

#[derive(Component, Default)]
pub(in crate::host) struct GitRepositoryLoadRevision(pub(in crate::host) u64);

pub(in crate::host) struct LoadRevisionMut<'a>(
    pub(in crate::host) &'a mut GitRepositoryLoadRevision,
);

impl LoadRevisionMut<'_> {
    pub(in crate::host) fn advance(&mut self) -> u64 {
        self.0.0 = self.0.0.wrapping_add(1).max(1);
        self.0.0
    }
}

#[derive(Component, Default)]
pub(in crate::host) struct GitRepositoryRevision(pub(super) u64);

#[derive(Component, Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::host) struct GitDiffRevealRanges(pub(in crate::host) Vec<(usize, usize)>);

pub(in crate::host) struct GitDiffRevealRangesMut<'a>(
    pub(in crate::host) &'a mut GitDiffRevealRanges,
);

impl GitDiffRevealRangesMut<'_> {
    const MAX_RANGES: usize = 256;

    pub(in crate::host) fn reveal(
        &mut self,
        viewport: Option<&GitDiffViewport>,
        rows: &[GitDiffRow],
        request: &GitDiffRevealRequest,
    ) -> bool {
        let Some(viewport) = viewport else {
            return false;
        };
        if request.generation != viewport.generation || request.revision != viewport.revision {
            return false;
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
            return false;
        }
        let mut ranges = self.0.0.clone();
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
        if merged == self.0.0 || merged.len() > Self::MAX_RANGES {
            return false;
        }
        self.0.0 = merged;
        true
    }
}

#[derive(Component, Default)]
pub(in crate::host) struct GitDiffProjectionState {
    generation: u64,
    lines: usize,
    revealed: Vec<(usize, usize)>,
}

pub(in crate::host) struct DiffProjectionMut<'a>(
    pub(in crate::host) &'a mut GitDiffProjectionState,
);

impl DiffProjectionMut<'_> {
    fn current(&self, snapshot: &GitPageSnapshot, revealed: &[(usize, usize)]) -> bool {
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
        self.0.generation == generation && self.0.lines == lines && self.0.revealed == revealed
    }

    pub(in crate::host) fn capture(
        &mut self,
        snapshot: &GitPageSnapshot,
        revealed: &[(usize, usize)],
    ) {
        self.0.generation = snapshot
            .diff_viewport
            .as_ref()
            .map(|viewport| viewport.generation)
            .unwrap_or_default();
        self.0.lines = snapshot
            .diff_viewport
            .as_ref()
            .map(|viewport| viewport.lines.len())
            .unwrap_or_default();
        self.0.revealed.clear();
        self.0.revealed.extend_from_slice(revealed);
    }
}

fn project_diff(
    mut pages: Query<(
        Entity,
        &mut GitState,
        Ref<GitDiffRevealRanges>,
        &mut GitDiffProjectionState,
    )>,
    mut ui_state: vmux_ecs::UiStateWriter<GitUiState>,
) {
    for (entity, mut state, revealed, mut projection) in &mut pages {
        if !state.is_changed() && !revealed.is_changed() {
            continue;
        }
        let mut projection = DiffProjectionMut(&mut projection);
        if projection.current(&state.snapshot, &revealed.0) {
            continue;
        }
        state
            .bypass_change_detection()
            .snapshot
            .project_diff_rows(&revealed.0, GitPageSnapshot::DIFF_CONTEXT_LINES);
        projection.capture(&state.snapshot, &revealed.0);
        if let Some(viewport) = state.snapshot.diff_viewport.as_ref() {
            ui_state.push(
                entity,
                GitDiffRowsPatch {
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
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(page) = pages.get(entity) else {
        return;
    };
    let projects = page.url.trim_end_matches('/') == "vmux://projects"
        || page.url.starts_with("vmux://projects/");
    if !crate::GitUrl::is_page(&page.url) && !projects {
        return;
    }
    if let Ok(state) = states.get(entity) {
        commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
            entity,
            &state.snapshot,
        ));
        return;
    }
    commands.entity(entity).insert(GitState::default());
}

type ChangedGitPages<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static vmux_ecs::PageMetadata),
    (With<GitState>, Changed<vmux_ecs::PageMetadata>),
>;

fn cleanup_inactive_views(pages: ChangedGitPages, mut commands: Commands) {
    for (entity, page) in &pages {
        let projects = page.url.trim_end_matches('/') == "vmux://projects"
            || page.url.starts_with("vmux://projects/");
        if !crate::GitUrl::is_page(&page.url) && !projects {
            commands
                .entity(entity)
                .remove::<(GitState, RepositoryPath, RepositoryName, CheckedOutBranch)>();
        }
    }
}

type ChangedGitSelections<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static GitState,
        Ref<'static, GitRepositoryRevision>,
        Option<&'static RepositoryPath>,
        Option<&'static RepositoryName>,
        Option<&'static CheckedOutBranch>,
    ),
    Or<(Changed<GitState>, Changed<GitRepositoryRevision>)>,
>;

fn sync_selection(pages: ChangedGitSelections, mut commands: Commands) {
    for (entity, state, _, current_path, current_name, current_branch) in &pages {
        let Some(repository) = crate::host::state::GitStateOps(state).repository() else {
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

#[derive(SystemParam)]
struct RepositoryViews<'w, 's> {
    selections: Query<
        'w,
        's,
        (
            &'static mut GitPageControllerState,
            &'static mut PendingBranchCheckout,
            &'static mut GitCommitResultSequence,
            &'static mut GitDiffRevealRanges,
        ),
    >,
    diff_queries: Query<'w, 's, &'static mut GitDiffQuery>,
    branch_queries: Query<'w, 's, &'static mut GitBranchFilesQuery>,
}

fn repository_request(
    trigger: On<UiEvent<GitRepositoryRequest>>,
    mut views: RepositoryViews,
    watch: Option<NonSendMut<GitWatch>>,
    loads: Repositories,
    mut states: GitStates,
    queued_jobs: QueuedGitJobs<GitJob>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let request = &trigger.event().payload;
    if states.repository_loading_request(webview, request) {
        return;
    }
    let path: PathBuf = request.path.clone().into();
    let cached = loads.cached(&path);
    let Some(revision) = states.start_repository(webview, request) else {
        return;
    };
    if let Some(cached) = cached {
        states.prime_repository(webview, cached);
    }
    if let Ok((mut controller, mut pending, mut result, mut revealed)) =
        views.selections.get_mut(webview)
    {
        let previous_panel = controller.focused_panel;
        *controller = GitPageControllerState::for_repository(request.branch.clone());
        controller.focused_panel = previous_panel;
        super::super::controller::ControllerUrl(&mut controller)
            .apply_url_commit((!request.commit.is_empty()).then(|| request.commit.clone()));
        pending.0.clear();
        result.0 = 0;
        revealed.0.clear();
    }
    if let Ok(mut query) = views.diff_queries.get_mut(webview) {
        GitDiffQueryMut(&mut query).invalidate();
    }
    if let Ok(mut query) = views.branch_queries.get_mut(webview) {
        GitBranchFilesQueryMut(&mut query).invalidate();
    }
    commands.entity(webview).remove::<(
        PendingGitDiff,
        PendingGitDiffSeek,
        BranchDiffCursor,
        BranchDiffPriority,
        PrefetchBudget,
        PageRepositorySource,
    )>();
    queued_jobs.cancel_for(webview, &mut commands);
    if let Some(mut watch) = watch {
        watch.release_subscription(webview);
    }
    commands.spawn((
        GitJob::new(webview),
        GitForegroundRead,
        RepositoryRequestIdentity::capture(&path),
        RepositoryJob {
            path,
            refresh_catalogs: true,
            revision,
        },
    ));
}

type GitStateQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Ref<'static, GitState>,
        Ref<'static, GitPageControllerState>,
        Ref<'static, GitDirectoryNavigation>,
    ),
>;

fn publish(views: GitStateQuery, mut commands: Commands) {
    for (entity, view, controller, directory) in &views {
        if view.is_changed() {
            commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
                entity,
                &view.snapshot,
            ));
        }
        if controller.is_changed() {
            commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
                entity,
                &*controller,
            ));
        }
        if directory.is_changed() {
            commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
                entity,
                &super::super::directory::GitDirectoryNavigationOps(&directory).state(),
            ));
        }
    }
}

#[cfg(test)]
mod tests;
