use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::state::PageControllerState;

use super::super::job::{DiffJob, DiffScopeKind, GitForegroundRead};
use super::super::job_runner::{CancelQueuedGitJobs, GitJob};
use super::super::repository::Repository;
use super::super::state::{GitDiffRevealRanges, GitRepositoryRevision, GitState};
use super::super::status::{FileGit, FileGitDiffStarted};
use super::branch_files::GitBranchFilesQuery;
use super::requests::{
    Generation, GitDiffQuery, GitDiffTarget, PendingGitDiff, PendingGitDiffSeek, PrefetchBudget,
};
use super::{
    BranchDiffContinuation, BranchDiffContinuationOf, BranchDiffCursor, BranchDiffPriority,
    CursorBatchReady, DiffPhaseSet, DiffSource,
};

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

fn page_targets(
    mut pages: Query<(
        Entity,
        &vmux_ecs::PageMetadata,
        Mut<GitState>,
        Ref<PageControllerState>,
        &mut GitDiffRevealRanges,
        Ref<GitRepositoryRevision>,
        Option<Ref<GitBranchFilesQuery>>,
        Option<&PendingGitDiff>,
        Option<&GitDiffQuery>,
        Option<&BranchDiffCursor>,
        Option<&BranchDiffPriority>,
    )>,
    routes: Query<&crate::RouteCodec>,
    mut commands: Commands,
) {
    let routes = routes.iter().next().copied().unwrap_or_default();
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
        if !crate::RouteMatch::from((routes, page.url.as_str())).0 {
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
        let Ok(target) = GitDiffTarget::try_from((&*state, &*controller)) else {
            commands.queue(CancelQueuedGitJobs::<DiffJob>::from(entity));
            if current.is_some() || pending.is_some() || state.snapshot.diff_viewport.is_some() {
                state.snapshot.diff_loading = false;
                state.snapshot.diff_viewport = None;
                state.snapshot.diff_rows.clear();
                revealed.0.clear();
            }
            commands.entity(entity).remove::<PageDiffState>();
            continue;
        };
        let page_revision = state.snapshot.nonce;
        let target_changed = current.is_some_and(|current| current.target != target)
            || pending.is_some_and(|pending| pending.target != target);
        if target_changed {
            commands.queue(CancelQueuedGitJobs::<DiffJob>::from(entity));
            state.snapshot.diff_loading = true;
            state.snapshot.diff_viewport = None;
            state.snapshot.diff_rows.clear();
            revealed.0.clear();
            commands.entity(entity).remove::<PageDiffState>();
        }
        if target.scope.kind == DiffScopeKind::Branch
            && branch_files.as_ref().is_none_or(|query| {
                !query.ready
                    || query.repository != target.repo_root
                    || query.reference != target.scope.reference
                    || query.page_revision != page_revision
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

fn start_requests(
    pending: Query<(
        Entity,
        &PendingGitDiff,
        Option<&GitDiffQuery>,
        Option<&DiffSource>,
        Option<&GitBranchFilesQuery>,
    )>,
    controllers: Query<&PageControllerState>,
    generations: Query<&Generation>,
    mut pages: Query<(&mut GitState, &mut GitDiffRevealRanges)>,
    mut files: Query<&mut FileGit>,
    continuations: Query<(Entity, &BranchDiffContinuationOf)>,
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
        } else if let Ok(mut file) = files.get_mut(entity) {
            let _ = FileGitDiffStarted::from((&mut *file, target_changed));
        } else {
            commands.entity(entity).remove::<PendingGitDiff>();
            continue;
        }
        let mut sequence = generations.get(entity).copied().unwrap_or_default();
        sequence.0 = sequence.0.max(generation).wrapping_add(1).max(1);
        generation = sequence.0;
        let target = pending.target.clone();
        let content = source
            .filter(|source| source.dirty)
            .map(|source| source.content.clone());
        commands.queue(CancelQueuedGitJobs::<DiffJob>::from(entity));
        for (continuation_entity, parent) in &continuations {
            if parent.0 == entity {
                commands.entity(continuation_entity).despawn();
            }
        }
        let query = GitDiffQuery {
            target: target.clone(),
            generation,
            revision: 0,
            file: pending.file,
            page_revision: pending.page_revision,
            cached_source: None,
            loading: true,
        };
        let mut job = DiffJob::from((&query, 0, content));
        let mut owner = commands.entity(entity);
        owner
            .remove::<(PendingGitDiff, PendingGitDiffSeek)>()
            .insert((query, sequence, PrefetchBudget::FRESH));
        if target.scope.kind == DiffScopeKind::Branch
            && let Some(branch_files) = branch_files
        {
            let mut cursor = BranchDiffCursor::from(branch_files.catalog.clone());
            let mut priority = BranchDiffPriority::default();
            if let Ok(controller) = controllers.get(entity)
                && cursor
                    .catalog
                    .0
                    .files
                    .iter()
                    .any(|entry| entry.path_bytes == controller.selected_branch_path_bytes)
            {
                priority.path = Some(controller.selected_branch_path_bytes.clone());
            }
            let _ = CursorBatchReady::from((&mut cursor, &mut priority, &mut job));
            owner.insert((cursor, priority));
        } else {
            owner.remove::<(BranchDiffCursor, BranchDiffPriority)>();
        }
        commands.spawn((
            GitJob { webview: entity },
            GitForegroundRead,
            Repository::from(target.repo_root),
            job,
        ));
    }
}

type PageDiffState = (
    GitDiffQuery,
    PendingGitDiff,
    PendingGitDiffSeek,
    BranchDiffCursor,
    BranchDiffPriority,
    PrefetchBudget,
);

fn start_pending_seek(
    mut pages: Query<(
        Entity,
        &GitState,
        &mut GitDiffQuery,
        Option<&mut PrefetchBudget>,
        &PendingGitDiffSeek,
        Option<&mut BranchDiffCursor>,
        Option<&mut BranchDiffPriority>,
    )>,
    continuations: Query<(Entity, &BranchDiffContinuationOf, &BranchDiffContinuation)>,
    mut commands: Commands,
) {
    for (entity, state, mut query, budget, pending, cursor, priority) in &mut pages {
        if pending.generation != query.generation
            || query.target.scope.kind != DiffScopeKind::Branch
        {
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
        let job = match (cursor, priority) {
            (Some(mut cursor), Some(mut priority)) => DiffJob::try_from((
                entity,
                &*query,
                &mut *cursor,
                &mut *priority,
                &continuations,
                pending.path_bytes.as_slice(),
                loaded,
                &mut commands,
            ))
            .ok(),
            _ => None,
        };
        commands.entity(entity).remove::<PendingGitDiffSeek>();
        let Some(job) = job else {
            continue;
        };
        match budget {
            Some(mut budget) => *budget = PrefetchBudget::FRESH,
            None => {
                commands.entity(entity).insert(PrefetchBudget::FRESH);
            }
        }
        query.loading = true;
        commands.spawn((
            GitJob { webview: entity },
            GitForegroundRead,
            Repository::from(query.target.repo_root.clone()),
            job,
        ));
    }
}
