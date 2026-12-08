use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::state::GitPageControllerState;

use super::super::job::{DiffJob, GitForegroundRead};
use super::super::job_runner::{GitJob, QueuedGitJobs};
use super::super::repository::GitRepository;
use super::super::state::{GitDiffRevealRanges, GitRepositoryRevision, GitState};
use super::super::status::FileGitStates;
use super::branch_files::GitBranchFilesQuery;
use super::requests::{
    Generation, GitDiffQuery, GitDiffTarget, PendingGitDiff, PendingGitDiffSeek, PrefetchBudget,
};
use super::{BranchDiffCursor, BranchDiffPriority, BranchDiffs, DiffPhaseSet, GitDiffSource};

pub(super) struct DiffSyncPlugin;

impl Plugin for DiffSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (page_targets, start_requests, start_pending_seek)
                .chain()
                .in_set(DiffPhaseSet::Sync),
        );
    }
}

#[allow(clippy::type_complexity)]
fn page_targets(
    mut pages: Query<(
        Entity,
        &vmux_ecs::PageMetadata,
        Mut<GitState>,
        Ref<GitPageControllerState>,
        &mut GitDiffRevealRanges,
        Ref<GitRepositoryRevision>,
        Option<Ref<GitBranchFilesQuery>>,
        Option<&PendingGitDiff>,
        Option<&GitDiffQuery>,
        Option<&BranchDiffCursor>,
        Option<&BranchDiffPriority>,
    )>,
    queued_diffs: QueuedGitJobs<DiffJob>,
    mut commands: Commands,
) {
    for (
        entity,
        page,
        mut state,
        controller,
        mut revealed,
        repository_revision,
        branch_files,
        pending,
        current,
        cursor,
        priority,
    ) in &mut pages
    {
        if !crate::GitUrl::is_page(&page.url) {
            continue;
        }
        if !state.is_changed()
            && !controller.is_changed()
            && !repository_revision.is_changed()
            && branch_files
                .as_ref()
                .is_none_or(|query| !query.is_changed())
        {
            continue;
        }
        let Some(target) = GitDiffTarget::for_page(&state, &controller) else {
            queued_diffs.cancel_for(entity, &mut commands);
            if current.is_some() || pending.is_some() || state.snapshot.diff_viewport.is_some() {
                state.snapshot.diff_loading = false;
                state.snapshot.diff_viewport = None;
                state.snapshot.diff_rows.clear();
                revealed.0.clear();
            }
            commands.entity(entity).remove::<(
                GitDiffQuery,
                PendingGitDiff,
                PendingGitDiffSeek,
                BranchDiffCursor,
                BranchDiffPriority,
                PrefetchBudget,
            )>();
            continue;
        };
        let page_revision = state.diff_revision();
        let target_changed = current.is_some_and(|current| current.target != target)
            || pending.is_some_and(|pending| pending.target != target);
        if target_changed {
            queued_diffs.cancel_for(entity, &mut commands);
            state.snapshot.diff_loading = true;
            state.snapshot.diff_viewport = None;
            state.snapshot.diff_rows.clear();
            revealed.0.clear();
            commands.entity(entity).remove::<(
                GitDiffQuery,
                PendingGitDiff,
                PendingGitDiffSeek,
                BranchDiffCursor,
                BranchDiffPriority,
                PrefetchBudget,
            )>();
        }
        if let Some(reference) = target.scope.branch_reference()
            && branch_files.as_ref().is_none_or(|query| {
                !query.ready
                    || !super::GitBranchFilesQueryOps(query).current(
                        &target.repo_root,
                        reference,
                        page_revision,
                    )
            })
        {
            continue;
        }
        if pending.is_some_and(|pending| {
            pending.target == target && pending.page_revision == Some(page_revision)
        }) || current.is_some_and(|current| {
            current.target == target && current.page_revision == Some(page_revision)
        }) {
            if let Some(query) = current {
                let selected = &controller.selected_branch_path_bytes;
                let has_priority = priority.is_some_and(|priority| priority.path.is_some());
                let contains_selected = cursor
                    .is_some_and(|cursor| cursor.loaded.contains(selected))
                    || priority.is_some_and(|priority| priority.path.as_deref() == Some(selected));
                let selection_changed = controller.is_changed() || !has_priority;
                if !selected.is_empty() && selection_changed && !contains_selected {
                    commands.entity(entity).insert(PendingGitDiffSeek {
                        path_bytes: selected.clone(),
                        generation: query.generation,
                    });
                }
            }
            continue;
        }
        commands.entity(entity).insert(PendingGitDiff {
            target,
            file: None,
            page_revision: Some(page_revision),
        });
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn start_requests(
    pending: Query<(
        Entity,
        &PendingGitDiff,
        Option<&GitDiffQuery>,
        Option<&GitDiffSource>,
        Option<&GitBranchFilesQuery>,
    )>,
    controllers: Query<&GitPageControllerState>,
    generations: Query<&Generation>,
    mut pages: Query<(&mut GitState, &mut GitDiffRevealRanges)>,
    mut files: FileGitStates,
    queued_diffs: QueuedGitJobs<DiffJob>,
    branch_diffs: BranchDiffs,
    mut commands: Commands,
) {
    for (entity, pending, current, source, branch_files) in &pending {
        let target_changed = current.is_none_or(|current| current.target != pending.target);
        let mut generation = current
            .map(|current| current.generation)
            .unwrap_or_default();
        if let Ok((mut page, mut revealed)) = pages.get_mut(entity) {
            if let Some(viewport) = page.snapshot.diff_viewport.as_ref() {
                generation = generation.max(viewport.generation);
            }
            page.snapshot.diff_loading = true;
            if target_changed {
                page.snapshot.diff_viewport = None;
                page.snapshot.diff_rows.clear();
                revealed.0.clear();
            }
        } else if files.contains(entity) {
            files.start_diff(entity, target_changed);
        } else {
            commands.entity(entity).remove::<PendingGitDiff>();
            continue;
        }
        let mut sequence = generations.get(entity).copied().unwrap_or_default();
        super::requests::GenerationMut(&mut sequence).observe(generation);
        generation = super::requests::GenerationMut(&mut sequence).advance();
        let target = pending.target.clone();
        let content = source
            .filter(|source| source.dirty)
            .map(|source| source.content.clone());
        queued_diffs.cancel_for(entity, &mut commands);
        branch_diffs.clear_continuations(entity, &mut commands);
        let query = GitDiffQuery {
            target: target.clone(),
            generation,
            revision: 0,
            file: pending.file,
            page_revision: pending.page_revision,
            cached_source: None,
            loading: true,
        };
        let mut job = super::GitDiffQueryOps(&query).diff_job(
            Vec::new(),
            None,
            PathBuf::new(),
            String::new(),
            0,
            false,
            0,
            content,
        );
        let mut owner = commands.entity(entity);
        owner
            .remove::<(PendingGitDiff, PendingGitDiffSeek)>()
            .insert((query, sequence, PrefetchBudget::fresh()));
        if target.scope.is_branch()
            && let Some(branch_files) = branch_files
        {
            let mut cursor = BranchDiffCursor::new(branch_files.catalog.clone());
            let mut priority = BranchDiffPriority::default();
            if let Ok(controller) = controllers.get(entity)
                && cursor
                    .catalog
                    .contains(&controller.selected_branch_path_bytes)
            {
                priority.path = Some(controller.selected_branch_path_bytes.clone());
            }
            let (paths, has_more) =
                super::BranchDiffCursorMut(&mut cursor).take_initial(&mut priority);
            job.branch_paths = paths;
            job.branch_source = cursor.catalog.source().to_path_buf();
            job.branch_merge_base = cursor.catalog.merge_base().to_string();
            job.branch_has_more = has_more;
            owner.insert((cursor, priority));
        } else {
            owner.remove::<(BranchDiffCursor, BranchDiffPriority)>();
        }
        commands.spawn((
            GitJob::new(entity),
            GitForegroundRead,
            GitRepository::at(target.repo_root),
            job,
        ));
    }
}

#[allow(clippy::type_complexity)]
fn start_pending_seek(
    mut pages: Query<(
        Entity,
        &GitState,
        &mut GitDiffQuery,
        Option<&mut PrefetchBudget>,
        &PendingGitDiffSeek,
    )>,
    mut branch_diffs: BranchDiffs,
    mut commands: Commands,
) {
    for (entity, state, mut query, budget, pending) in &mut pages {
        if pending.generation != query.generation || !query.target.scope.is_branch() {
            commands.entity(entity).remove::<PendingGitDiffSeek>();
            continue;
        }
        if query.loading {
            continue;
        }
        let loaded = state
            .snapshot
            .diff_viewport
            .as_ref()
            .map(|viewport| {
                viewport
                    .first_line
                    .saturating_add(u32::try_from(viewport.lines.len()).unwrap_or(u32::MAX))
            })
            .unwrap_or_default();
        let job = branch_diffs.seek_job(entity, &query, &pending.path_bytes, loaded, &mut commands);
        commands.entity(entity).remove::<PendingGitDiffSeek>();
        let Some(job) = job else {
            continue;
        };
        match budget {
            Some(mut budget) => super::requests::PrefetchBudgetMut(&mut budget).restart(),
            None => {
                commands.entity(entity).insert(PrefetchBudget::fresh());
            }
        }
        query.loading = true;
        commands.spawn((
            GitJob::new(entity),
            GitForegroundRead,
            GitRepository::at(query.target.repo_root.clone()),
            job,
        ));
    }
}
