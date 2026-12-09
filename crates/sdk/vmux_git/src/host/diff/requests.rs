use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    GitDiffNextRequest, GitDiffRetryRequest, GitDiffRevealRequest, GitDiffSeekRequest,
};
use crate::state::{GitPageControllerState, GitPanel};

use super::super::job::{DiffJob, DiffScope, GitForegroundRead};
use super::super::job_runner::GitJob;
use super::super::repository::{DiffSource, GitRepository};
use super::super::state::{GitDiffRevealRanges, GitDiffRevealRangesMut, GitState};
use super::super::status::{FileGit, FileGitOps, FileGitStates};
use super::{BranchDiffCursor, BranchDiffCursorOps, BranchDiffs, GitDiffSource};

pub(super) struct DiffRequestsPlugin;

impl Plugin for DiffRequestsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            GitDiffRevealRequest,
            GitDiffNextRequest,
            GitDiffSeekRequest,
            GitDiffRetryRequest,
        )>())
        .add_observer(seed)
        .add_observer(file_refresh)
        .add_observer(reveal)
        .add_observer(load_next)
        .add_observer(seek)
        .add_observer(retry);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct GitDiffTarget {
    pub(super) repo_root: PathBuf,
    pub(super) path: PathBuf,
    pub(super) path_bytes: Vec<u8>,
    pub(super) scope: DiffScope,
}

impl GitDiffTarget {
    pub(super) fn for_page(state: &GitState, controller: &GitPageControllerState) -> Option<Self> {
        crate::host::state::GitStateOps(state).repository()?;
        let repo_root = PathBuf::from(crate::host::state::GitStateOps(state).workspace());
        if repo_root.as_os_str().is_empty() {
            return None;
        }
        match controller.focused_panel {
            GitPanel::Branches if !controller.selected_branch.is_empty() => Some(Self {
                repo_root,
                path: PathBuf::new(),
                path_bytes: Vec::new(),
                scope: DiffScope::branch(controller.selected_branch.clone()),
            }),
            GitPanel::Commits if !controller.selected_commit.is_empty() => Some(Self {
                repo_root,
                path: PathBuf::new(),
                path_bytes: Vec::new(),
                scope: DiffScope::commit(controller.selected_commit.clone()),
            }),
            GitPanel::Stash if !controller.selected_stash.is_empty() => Some(Self {
                repo_root,
                path: PathBuf::new(),
                path_bytes: Vec::new(),
                scope: DiffScope::stash(controller.selected_stash.clone()),
            }),
            GitPanel::Files if !controller.selected_abs_path.is_empty() => Some(Self {
                repo_root,
                path: PathBuf::from(&controller.selected_abs_path),
                path_bytes: controller.selected_path_bytes.clone(),
                scope: DiffScope::file(),
            }),
            _ => None,
        }
    }

    pub(super) fn for_file(file: &FileGit) -> Option<Self> {
        let repo_root = FileGitOps(file).repo_root()?;
        Some(Self {
            repo_root,
            path: FileGitOps(file).path().into(),
            path_bytes: Vec::new(),
            scope: DiffScope::file(),
        })
    }
}

#[derive(Component)]
pub(in crate::host) struct PendingGitDiff {
    pub(super) target: GitDiffTarget,
    pub(super) file: Option<FileDiffIdentity>,
    pub(super) page_revision: Option<u32>,
}

#[derive(Component)]
pub(in crate::host) struct PendingGitDiffSeek {
    pub(super) path_bytes: Vec<u8>,
    pub(super) generation: u64,
}

#[derive(Clone, Copy)]
pub(super) struct FileDiffIdentity {
    pub(super) document: u64,
    pub(super) refresh: u64,
}

#[derive(Component, Clone)]
pub(in crate::host) struct GitDiffQuery {
    pub(super) target: GitDiffTarget,
    pub(super) generation: u64,
    pub(super) revision: u64,
    pub(super) file: Option<FileDiffIdentity>,
    pub(super) page_revision: Option<u32>,
    pub(super) cached_source: Option<DiffSource>,
    pub(super) loading: bool,
}

#[derive(Component, Clone, Copy, Default)]
pub(super) struct Generation(pub(super) u64);

pub(super) struct GenerationMut<'a>(pub(super) &'a mut Generation);

impl GenerationMut<'_> {
    pub(super) fn observe(&mut self, value: u64) {
        self.0.0 = self.0.0.max(value);
    }

    pub(super) fn advance(&mut self) -> u64 {
        self.0.0 = self.0.0.wrapping_add(1).max(1);
        self.0.0
    }
}

#[derive(Component, Clone, Copy, Default)]
pub(in crate::host) struct PrefetchBudget {
    pub(super) batches: u8,
    pub(super) rows: u32,
}

impl PrefetchBudget {
    pub(super) const WINDOW_ROWS: u32 = 640;
    const BATCHES: u8 = 4;
    const ROWS: u32 = Self::WINDOW_ROWS * Self::BATCHES as u32;

    pub(super) fn fresh() -> Self {
        Self {
            batches: Self::BATCHES,
            rows: Self::ROWS,
        }
    }
}

pub(in crate::host) struct PrefetchBudgetMut<'a>(pub(in crate::host) &'a mut PrefetchBudget);

impl PrefetchBudgetMut<'_> {
    fn arm(&mut self) {
        if self.0.batches == 0 || self.0.rows == 0 {
            self.restart();
        }
    }

    pub(super) fn restart(&mut self) {
        self.0.batches = PrefetchBudget::BATCHES;
        self.0.rows = PrefetchBudget::ROWS;
    }

    pub(in crate::host) fn continue_after(&mut self, rows: u32) -> bool {
        self.0.batches = self.0.batches.saturating_sub(1);
        self.0.rows = self.0.rows.saturating_sub(rows);
        self.0.batches > 0 && self.0.rows > 0
    }
}

impl GitDiffQuery {
    #[cfg(test)]
    pub(in crate::host) fn for_test(generation: u64) -> Self {
        Self {
            target: GitDiffTarget {
                repo_root: PathBuf::from("/repo"),
                path: PathBuf::from("/repo/file.rs"),
                path_bytes: Vec::new(),
                scope: DiffScope::file(),
            },
            generation,
            revision: 0,
            file: None,
            page_revision: None,
            cached_source: None,
            loading: false,
        }
    }

    #[cfg(test)]
    pub(in crate::host) fn for_test_loading(generation: u64) -> Self {
        let mut query = Self::for_test(generation);
        query.loading = true;
        query
    }
}

pub(in crate::host) struct GitDiffQueryOps<'a>(pub(in crate::host) &'a GitDiffQuery);

impl GitDiffQueryOps<'_> {
    pub(in crate::host) fn accepts(&self, generation: u64) -> bool {
        self.0.generation == generation
    }

    #[cfg(test)]
    pub(in crate::host) fn is_loading(&self) -> bool {
        self.0.loading
    }

    pub(in crate::host) fn parked(&self) -> GitDiffQuery {
        let mut query = self.0.clone();
        query.loading = false;
        query
    }

    pub(in crate::host) fn accepts_file(&self, generation: u64, file: &FileGit) -> bool {
        self.accepts(generation)
            && self.0.file.is_some_and(|identity| {
                FileGitOps(file).accepts(identity.document, identity.refresh)
            })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn diff_job(
        &self,
        branch_paths: Vec<Vec<u8>>,
        document: Option<DiffSource>,
        branch_source: PathBuf,
        branch_merge_base: String,
        branch_top_line: u32,
        branch_has_more: bool,
        top_line: u32,
        content: Option<String>,
    ) -> DiffJob {
        DiffJob {
            path: self.0.target.path.clone(),
            scope: self.0.target.scope.clone(),
            branch_paths,
            cached_source: document.or_else(|| self.0.cached_source.clone()),
            branch_source,
            branch_merge_base,
            branch_top_line,
            branch_has_more,
            generation: self.0.generation,
            top_line,
            rows: PrefetchBudget::WINDOW_ROWS,
            content,
        }
    }
}

pub(in crate::host) struct GitDiffQueryMut<'a>(pub(in crate::host) &'a mut GitDiffQuery);

impl GitDiffQueryMut<'_> {
    pub(in crate::host) fn invalidate(&mut self) {
        self.0.generation = self.0.generation.wrapping_add(1).max(1);
        self.0.cached_source = None;
        self.0.loading = false;
    }

    pub(in crate::host) fn complete_load(&mut self) -> u64 {
        self.0.loading = false;
        self.0.revision = self.0.revision.wrapping_add(1).max(1);
        self.0.revision
    }

    pub(in crate::host) fn cache_source(&mut self, source: Option<DiffSource>, has_more: bool) {
        if !self.0.target.scope.is_branch() {
            self.0.cached_source = has_more.then_some(source).flatten();
        }
    }
}

#[derive(EntityEvent)]
pub(in crate::host) struct FileDiffRefresh {
    #[event_target]
    pub(in crate::host) entity: Entity,
}

fn seed(
    event: On<Add<GitDiffQuery>>,
    queries: Query<(&GitDiffQuery, Option<&Generation>)>,
    mut commands: Commands,
) {
    let entity = event.event_target();
    let Ok((query, current)) = queries.get(entity) else {
        return;
    };
    let mut generation = current.copied().unwrap_or_default();
    GenerationMut(&mut generation).observe(query.generation);
    commands.entity(entity).insert(generation);
}

fn reveal(
    trigger: On<UiEvent<GitDiffRevealRequest>>,
    mut states: Query<(&mut GitState, &mut GitDiffRevealRanges)>,
    mut files: FileGitStates,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    if let Ok((state, mut revealed)) = states.get_mut(entity) {
        GitDiffRevealRangesMut(&mut revealed).reveal(
            state.snapshot.diff_viewport.as_ref(),
            &state.snapshot.diff_rows,
            request,
        );
        return;
    }
    files.reveal_diff(entity, request);
}

#[allow(clippy::type_complexity)]
fn load_next(
    trigger: On<UiEvent<GitDiffNextRequest>>,
    mut pages: Query<(
        &GitState,
        &mut GitDiffQuery,
        Option<&mut PrefetchBudget>,
        Option<&PendingGitDiffSeek>,
    )>,
    sources: Query<&GitDiffSource>,
    mut branch_diffs: BranchDiffs,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok((state, mut query, budget, pending)) = pages.get_mut(entity) else {
        return;
    };
    let Some(viewport) = state.snapshot.diff_viewport.as_ref() else {
        return;
    };
    let request = &trigger.event().payload;
    if request.generation != viewport.generation
        || request.revision != viewport.revision
        || request.generation != query.generation
    {
        return;
    }
    let loaded = viewport
        .first_line
        .saturating_add(u32::try_from(viewport.lines.len()).unwrap_or(u32::MAX));
    if query.loading || !viewport.has_more || pending.is_some() {
        return;
    }
    let content = sources
        .get(entity)
        .ok()
        .filter(|source| source.dirty)
        .map(|source| source.content.clone());
    match budget {
        Some(mut budget) => PrefetchBudgetMut(&mut budget).arm(),
        None => {
            commands.entity(entity).insert(PrefetchBudget::fresh());
        }
    }
    query.loading = true;
    let job = branch_diffs.next_job(entity, &query, loaded, content, &mut commands);
    commands.spawn((
        GitJob::new(entity),
        GitForegroundRead,
        GitRepository::at(query.target.repo_root.clone()),
        job,
    ));
}

fn seek(
    trigger: On<UiEvent<GitDiffSeekRequest>>,
    pages: Query<(&GitState, &GitDiffQuery, &BranchDiffCursor)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok((state, query, cursor)) = pages.get(entity) else {
        return;
    };
    let Some(viewport) = state.snapshot.diff_viewport.as_ref() else {
        return;
    };
    let request = &trigger.event().payload;
    if request.generation != query.generation
        || request.generation != viewport.generation
        || request.revision > viewport.revision
    {
        return;
    }
    let Some(path_bytes) = BranchDiffCursorOps(cursor).path_for_label(&request.path) else {
        return;
    };
    if cursor.loaded.contains(&path_bytes) {
        return;
    }
    commands.entity(entity).insert(PendingGitDiffSeek {
        path_bytes,
        generation: query.generation,
    });
}

fn retry(
    trigger: On<UiEvent<GitDiffRetryRequest>>,
    mut pages: Query<(&mut GitState, &GitDiffQuery, &mut GitDiffRevealRanges)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok((mut state, query, _)) = pages.get_mut(entity) else {
        return;
    };
    state.snapshot.diff_loading = true;
    commands.entity(entity).insert(PendingGitDiff {
        target: query.target.clone(),
        file: query.file,
        page_revision: query.page_revision,
    });
}

fn file_refresh(trigger: On<FileDiffRefresh>, files: Query<&FileGit>, mut commands: Commands) {
    let Ok(file) = files.get(trigger.entity) else {
        return;
    };
    let Some(target) = GitDiffTarget::for_file(file) else {
        return;
    };
    let (document, refresh) = FileGitOps(file).identity();
    commands.entity(trigger.entity).insert(PendingGitDiff {
        target,
        file: Some(FileDiffIdentity { document, refresh }),
        page_revision: None,
    });
}
