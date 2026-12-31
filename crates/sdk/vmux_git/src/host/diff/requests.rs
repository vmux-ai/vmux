use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{DiffNextRequest, DiffRetryRequest, DiffRevealRequest, DiffSeekRequest};
use crate::state::{PageControllerState, Panel};

use super::super::job::{DiffJob, DiffScope, DiffScopeKind, GitForegroundRead};
use super::super::job_runner::GitJob;
use super::super::repository::{DiffSource as CachedDiffSource, Repository};
use super::super::state::{GitDiffRevealRanges, GitState};
use super::super::status::{FileGit, FileGitDiffProjected};
use super::{
    BranchDiffContinuation, BranchDiffContinuationOf, BranchDiffCursor, BranchDiffPriority,
    DiffSource,
};

pub(super) struct DiffRequestsPlugin;

impl Plugin for DiffRequestsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            DiffRevealRequest,
            DiffNextRequest,
            DiffSeekRequest,
            DiffRetryRequest,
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
pub(in crate::host) struct GitDiffTarget {
    pub(in crate::host) repo_root: PathBuf,
    pub(in crate::host) path: PathBuf,
    pub(in crate::host) path_bytes: Vec<u8>,
    pub(in crate::host) scope: DiffScope,
}

impl TryFrom<(&GitState, &PageControllerState)> for GitDiffTarget {
    type Error = ();

    fn try_from(
        (state, controller): (&GitState, &PageControllerState),
    ) -> Result<Self, Self::Error> {
        state.snapshot.repository.as_ref().ok_or(())?;
        let repo_root = PathBuf::from(&state.snapshot.workspace);
        if repo_root.as_os_str().is_empty() {
            return Err(());
        }
        match controller.focused_panel {
            Panel::Branches if !controller.selected_branch.is_empty() => Ok(Self {
                repo_root,
                path: PathBuf::new(),
                path_bytes: Vec::new(),
                scope: DiffScope {
                    kind: DiffScopeKind::Branch,
                    reference: controller.selected_branch.clone(),
                },
            }),
            Panel::Commits if !controller.selected_commit.is_empty() => Ok(Self {
                repo_root,
                path: PathBuf::new(),
                path_bytes: Vec::new(),
                scope: DiffScope {
                    kind: DiffScopeKind::Commit,
                    reference: controller.selected_commit.clone(),
                },
            }),
            Panel::Stash if !controller.selected_stash.is_empty() => Ok(Self {
                repo_root,
                path: PathBuf::new(),
                path_bytes: Vec::new(),
                scope: DiffScope {
                    kind: DiffScopeKind::Stash,
                    reference: controller.selected_stash.clone(),
                },
            }),
            Panel::Files if !controller.selected_abs_path.is_empty() => Ok(Self {
                repo_root,
                path: PathBuf::from(&controller.selected_abs_path),
                path_bytes: controller.selected_path_bytes.clone(),
                scope: DiffScope::FILE,
            }),
            _ => Err(()),
        }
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
pub(in crate::host) struct FileDiffIdentity {
    pub(in crate::host) document: u64,
    pub(in crate::host) refresh: u64,
}

#[derive(Component, Clone)]
pub(in crate::host) struct GitDiffQuery {
    pub(in crate::host) target: GitDiffTarget,
    pub(in crate::host) generation: u64,
    pub(in crate::host) revision: u64,
    pub(in crate::host) file: Option<FileDiffIdentity>,
    pub(in crate::host) page_revision: Option<u32>,
    pub(in crate::host) cached_source: Option<CachedDiffSource>,
    pub(in crate::host) loading: bool,
}

#[derive(Component, Clone, Copy, Default)]
pub(super) struct Generation(pub(super) u64);

#[derive(Component, Clone, Copy, Default)]
pub(in crate::host) struct PrefetchBudget {
    pub(in crate::host) batches: u8,
    pub(in crate::host) rows: u32,
}

impl PrefetchBudget {
    pub(super) const WINDOW_ROWS: u32 = 640;
    const BATCHES: u8 = 4;
    const ROWS: u32 = Self::WINDOW_ROWS * Self::BATCHES as u32;
    pub(super) const FRESH: Self = Self {
        batches: Self::BATCHES,
        rows: Self::ROWS,
    };
}

impl GitDiffQuery {
    #[cfg(test)]
    pub(in crate::host) fn for_test(generation: u64) -> Self {
        Self {
            target: GitDiffTarget {
                repo_root: PathBuf::from("/repo"),
                path: PathBuf::from("/repo/file.rs"),
                path_bytes: Vec::new(),
                scope: DiffScope::FILE,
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

impl From<(&GitDiffQuery, u32, Option<String>)> for DiffJob {
    fn from((query, top_line, content): (&GitDiffQuery, u32, Option<String>)) -> Self {
        Self {
            path: query.target.path.clone(),
            scope: query.target.scope.clone(),
            branch_paths: Vec::new(),
            cached_source: query.cached_source.clone(),
            branch_source: PathBuf::new(),
            branch_merge_base: String::new(),
            branch_top_line: 0,
            branch_has_more: false,
            generation: query.generation,
            top_line,
            rows: PrefetchBudget::WINDOW_ROWS,
            content,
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
    generation.0 = generation.0.max(query.generation);
    commands.entity(entity).insert(generation);
}

fn reveal(
    trigger: On<UiEvent<DiffRevealRequest>>,
    mut states: Query<(&mut GitState, &mut GitDiffRevealRanges)>,
    mut files: Query<&mut FileGit>,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    if let Ok((state, mut revealed)) = states.get_mut(entity) {
        if let Ok(next) = GitDiffRevealRanges::try_from((
            &*revealed,
            state.snapshot.diff_viewport.as_ref(),
            state.snapshot.diff_rows.as_slice(),
            request,
        )) {
            *revealed = next;
        }
        return;
    }
    let Ok(mut file) = files.get_mut(entity) else {
        return;
    };
    if let Ok(next) = GitDiffRevealRanges::try_from((
        &file.revealed_diff,
        file.state.diff_viewport.as_ref(),
        file.state.diff_rows.as_slice(),
        request,
    )) {
        file.revealed_diff = next;
        let _ = FileGitDiffProjected::from(&mut *file);
    }
}

fn load_next(
    trigger: On<UiEvent<DiffNextRequest>>,
    mut pages: Query<(
        &GitState,
        &mut GitDiffQuery,
        Option<&mut PrefetchBudget>,
        Option<&PendingGitDiffSeek>,
        Option<&mut BranchDiffCursor>,
        Option<&mut BranchDiffPriority>,
    )>,
    sources: Query<&DiffSource>,
    continuations: Query<(Entity, &BranchDiffContinuationOf, &BranchDiffContinuation)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok((state, mut query, budget, pending, mut cursor, mut priority)) = pages.get_mut(entity)
    else {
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
        Some(mut budget) => {
            if budget.batches == 0 || budget.rows == 0 {
                *budget = PrefetchBudget::FRESH;
            }
        }
        None => {
            commands.entity(entity).insert(PrefetchBudget::FRESH);
        }
    }
    query.loading = true;
    let job = DiffJob::from((
        entity,
        &*query,
        cursor.as_deref_mut(),
        priority.as_deref_mut(),
        &continuations,
        loaded,
        content,
        &mut commands,
    ));
    commands.spawn((
        GitJob { webview: entity },
        GitForegroundRead,
        Repository::from(query.target.repo_root.clone()),
        job,
    ));
}

fn seek(
    trigger: On<UiEvent<DiffSeekRequest>>,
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
    let Some(path_bytes) = cursor
        .catalog
        .0
        .files
        .iter()
        .find(|entry| String::from_utf8_lossy(&entry.path_bytes) == request.path)
        .map(|entry| entry.path_bytes.clone())
    else {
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
    trigger: On<UiEvent<DiffRetryRequest>>,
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
    if file.state.repo_root.is_empty() {
        return;
    }
    let target = GitDiffTarget {
        repo_root: PathBuf::from(&file.state.repo_root),
        path: PathBuf::from(&file.state.path),
        path_bytes: Vec::new(),
        scope: DiffScope::FILE,
    };
    commands.entity(trigger.entity).insert(PendingGitDiff {
        target,
        file: Some(FileDiffIdentity {
            document: file.document,
            refresh: file.generation,
        }),
        page_revision: None,
    });
}
