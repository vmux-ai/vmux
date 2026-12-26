use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use super::GitUpdateSet;
use super::job::DiffJob;
use super::repository::{BranchFilesCatalog, DiffSource};
use branch_files::BranchFilesPlugin;
pub(super) use branch_files::GitBranchFilesQuery;
use requests::DiffRequestsPlugin;
#[cfg(test)]
pub(super) use requests::{FileDiffIdentity, GitDiffTarget};
pub(super) use requests::{
    FileDiffRefresh, GitDiffQuery, PendingGitDiff, PendingGitDiffSeek, PrefetchBudget,
};
use sync::DiffSyncPlugin;

mod branch_files;
mod requests;
mod sync;

#[vmux_ecs::system_set]
enum DiffPhaseSet {
    BranchFiles,
    Sync,
}

pub(super) struct DiffPlugin;

impl Plugin for DiffPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (DiffPhaseSet::BranchFiles, DiffPhaseSet::Sync)
                .chain()
                .in_set(GitUpdateSet::Diff),
        )
        .add_plugins((BranchFilesPlugin, DiffRequestsPlugin, DiffSyncPlugin));
    }
}

#[derive(Component, Clone, Debug, Default)]
pub struct GitDiffSource {
    pub content: String,
    pub dirty: bool,
}

#[derive(Component, Clone)]
pub(super) struct BranchDiffCursor {
    catalog: BranchFilesCatalog,
    loaded: HashSet<Vec<u8>>,
    in_flight: HashSet<Vec<u8>>,
    next: usize,
    next_continuation: u64,
}

#[derive(Component, Clone, Default)]
pub(super) struct BranchDiffPriority {
    path: Option<Vec<u8>>,
    nearby: Option<usize>,
}

#[derive(Component, Clone, Copy)]
pub(super) struct BranchDiffContinuationOf(Entity);

#[derive(Component, Clone)]
pub(super) struct BranchDiffContinuation {
    order: u64,
    paths: Vec<Vec<u8>>,
    top_line: u32,
    document: Option<DiffSource>,
}

impl BranchDiffCursor {
    const PATH_BATCH_SIZE: usize = 4;

    fn new(catalog: BranchFilesCatalog) -> Self {
        Self {
            catalog,
            loaded: HashSet::new(),
            in_flight: HashSet::new(),
            next: 0,
            next_continuation: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct BranchCursorHasUnloaded(bool);

impl From<&BranchDiffCursor> for BranchCursorHasUnloaded {
    fn from(cursor: &BranchDiffCursor) -> Self {
        for index in cursor.next..cursor.catalog.len() {
            if cursor.catalog.path(index).is_some_and(|path| {
                !cursor.loaded.contains(path) && !cursor.in_flight.contains(path)
            }) {
                return Self(true);
            }
        }
        Self(false)
    }
}

#[derive(Clone, Copy)]
struct CursorAdvanced;

impl From<&mut BranchDiffCursor> for CursorAdvanced {
    fn from(cursor: &mut BranchDiffCursor) -> Self {
        while cursor.next < cursor.catalog.len()
            && cursor
                .catalog
                .path(cursor.next)
                .is_some_and(|path| cursor.loaded.contains(path) || cursor.in_flight.contains(path))
        {
            cursor.next += 1;
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct CursorBatchReady;

impl From<(&mut BranchDiffCursor, &mut Vec<Vec<u8>>)> for CursorBatchReady {
    fn from((cursor, paths): (&mut BranchDiffCursor, &mut Vec<Vec<u8>>)) -> Self {
        while paths.len() < BranchDiffCursor::PATH_BATCH_SIZE {
            let _ = CursorAdvanced::from(&mut *cursor);
            let Some(path) = cursor.catalog.path(cursor.next).map(<[u8]>::to_vec) else {
                break;
            };
            cursor.next += 1;
            if cursor.in_flight.insert(path.clone()) {
                paths.push(path);
            }
        }
        let _ = CursorAdvanced::from(cursor);
        Self
    }
}

impl From<(&mut BranchDiffCursor, &mut BranchDiffPriority, &mut DiffJob)> for CursorBatchReady {
    fn from(
        (cursor, priority, job): (&mut BranchDiffCursor, &mut BranchDiffPriority, &mut DiffJob),
    ) -> Self {
        if let Some(path) = priority.path.clone()
            && let Some(index) = cursor.catalog.position(&path)
            && !cursor.loaded.contains(&path)
            && cursor.in_flight.insert(path.clone())
        {
            priority.nearby = Some(index.saturating_add(1));
            let _ = CursorAdvanced::from(&mut *cursor);
            job.branch_paths = vec![path];
            job.branch_has_more = BranchCursorHasUnloaded::from(&*cursor).0;
        } else {
            let mut paths = Vec::with_capacity(BranchDiffCursor::PATH_BATCH_SIZE);
            let _ = Self::from((&mut *cursor, &mut paths));
            job.branch_has_more = !paths.is_empty() && BranchCursorHasUnloaded::from(&*cursor).0;
            job.branch_paths = paths;
        }
        job.branch_source = cursor.catalog.source().to_path_buf();
        job.branch_merge_base = cursor.catalog.merge_base().to_string();
        Self
    }
}

#[derive(SystemParam)]
pub(super) struct BranchDiffs<'w, 's> {
    cursors: Query<'w, 's, &'static mut BranchDiffCursor>,
    priorities: Query<'w, 's, &'static mut BranchDiffPriority>,
    continuations: Query<
        'w,
        's,
        (
            Entity,
            &'static BranchDiffContinuationOf,
            &'static BranchDiffContinuation,
        ),
    >,
}

impl
    From<(
        &GitDiffQuery,
        &BranchDiffCursor,
        Vec<Vec<u8>>,
        Option<DiffSource>,
        u32,
        bool,
        u32,
        Option<String>,
    )> for DiffJob
{
    fn from(
        (
            query,
            cursor,
            branch_paths,
            document,
            branch_top_line,
            branch_has_more,
            top_line,
            content,
        ): (
            &GitDiffQuery,
            &BranchDiffCursor,
            Vec<Vec<u8>>,
            Option<DiffSource>,
            u32,
            bool,
            u32,
            Option<String>,
        ),
    ) -> Self {
        Self {
            path: query.target.path.clone(),
            scope: query.target.scope.clone(),
            branch_paths,
            cached_source: document.or_else(|| query.cached_source.clone()),
            branch_source: cursor.catalog.source().to_path_buf(),
            branch_merge_base: cursor.catalog.merge_base().to_string(),
            branch_top_line,
            branch_has_more,
            generation: query.generation,
            top_line,
            rows: PrefetchBudget::WINDOW_ROWS,
            content,
        }
    }
}

impl BranchDiffs<'_, '_> {
    fn has_continuations(&self, owner: Entity, excluding: Option<Entity>) -> bool {
        self.continuations
            .iter()
            .any(|(entity, parent, _)| parent.0 == owner && Some(entity) != excluding)
    }

    fn next_continuation(&self, owner: Entity) -> Option<(Entity, BranchDiffContinuation)> {
        self.continuations
            .iter()
            .filter(|(_, parent, _)| parent.0 == owner)
            .min_by_key(|(_, _, continuation)| continuation.order)
            .map(|(entity, _, continuation)| (entity, continuation.clone()))
    }

    fn matching_continuation(
        &self,
        owner: Entity,
        path: &[u8],
    ) -> Option<(Entity, BranchDiffContinuation)> {
        self.continuations
            .iter()
            .filter(|(_, parent, c)| parent.0 == owner && c.paths.iter().any(|p| p == path))
            .min_by_key(|(_, _, continuation)| continuation.order)
            .map(|(entity, _, continuation)| (entity, continuation.clone()))
    }

    fn seek_job(
        &mut self,
        owner: Entity,
        query: &GitDiffQuery,
        path: &[u8],
        top_line: u32,
        commands: &mut Commands,
    ) -> Option<DiffJob> {
        let matched = self.matching_continuation(owner, path);
        let has_continuations = self.has_continuations(owner, None);
        let mut cursor = self.cursors.get_mut(owner).ok()?;
        let mut priority = self.priorities.get_mut(owner).ok()?;
        let index = cursor.catalog.position(path)?;
        if cursor.loaded.contains(path) || !cursor.in_flight.insert(path.to_vec()) {
            return None;
        }
        priority.path = Some(path.to_vec());
        priority.nearby = Some(index.saturating_add(1));
        if let Some((entity, continuation)) = matched {
            commands.entity(entity).despawn();
            cursor.in_flight.extend(continuation.paths.iter().cloned());
            return Some(DiffJob::from((
                query,
                &*cursor,
                continuation.paths,
                continuation.document,
                continuation.top_line,
                true,
                top_line,
                None,
            )));
        }
        let has_more = BranchCursorHasUnloaded::from(&*cursor).0 || has_continuations;
        Some(DiffJob::from((
            query,
            &*cursor,
            vec![path.to_vec()],
            None,
            0,
            has_more,
            top_line,
            None,
        )))
    }

    fn next_nearby_job(
        &mut self,
        owner: Entity,
        query: &GitDiffQuery,
        top_line: u32,
        commands: &mut Commands,
    ) -> Option<DiffJob> {
        let mut index = self.priorities.get(owner).ok()?.nearby?;
        loop {
            let next_path = self
                .cursors
                .get(owner)
                .ok()?
                .catalog
                .path(index)
                .map(<[u8]>::to_vec);
            let Some(path) = next_path else {
                if let Ok(mut priority) = self.priorities.get_mut(owner) {
                    priority.nearby = None;
                }
                return None;
            };
            index += 1;
            if let Ok(mut priority) = self.priorities.get_mut(owner) {
                priority.nearby = Some(index);
            }
            if let Some(job) = self.seek_job(owner, query, &path, top_line, commands) {
                return Some(job);
            }
        }
    }

    fn next_job(
        &mut self,
        owner: Entity,
        query: &GitDiffQuery,
        top_line: u32,
        content: Option<String>,
        commands: &mut Commands,
    ) -> DiffJob {
        if let Some(path) = self.priorities.get(owner).ok().and_then(|p| p.path.clone())
            && let Some(job) = self.seek_job(owner, query, &path, top_line, commands)
        {
            return job;
        }
        if let Some(job) = self.next_nearby_job(owner, query, top_line, commands) {
            return job;
        }
        if let Some((entity, continuation)) = self.next_continuation(owner)
            && let Ok(mut cursor) = self.cursors.get_mut(owner)
        {
            commands.entity(entity).despawn();
            cursor.in_flight.extend(continuation.paths.iter().cloned());
            return DiffJob::from((
                query,
                &*cursor,
                continuation.paths,
                continuation.document,
                continuation.top_line,
                true,
                top_line,
                content,
            ));
        }
        let has_continuations = self.has_continuations(owner, None);
        if let Ok(mut cursor) = self.cursors.get_mut(owner) {
            let mut paths = Vec::with_capacity(BranchDiffCursor::PATH_BATCH_SIZE);
            let _ = CursorBatchReady::from((&mut *cursor, &mut paths));
            if !paths.is_empty() {
                let has_more = BranchCursorHasUnloaded::from(&*cursor).0 || has_continuations;
                return DiffJob::from((
                    query, &*cursor, paths, None, 0, has_more, top_line, content,
                ));
            }
        }
        DiffJob::from((query, top_line, content))
    }

    pub(super) fn complete(
        &mut self,
        owner: Entity,
        paths: &[Vec<u8>],
        (top_line, loaded_lines, page_complete, succeeded): (u32, u32, bool, bool),
        document: Option<DiffSource>,
        commands: &mut Commands,
    ) -> bool {
        let queued = !succeeded || !page_complete;
        let has_unloaded = {
            let Ok(mut cursor) = self.cursors.get_mut(owner) else {
                return false;
            };
            for path in paths {
                cursor.in_flight.remove(path);
                if succeeded && page_complete {
                    cursor.loaded.insert(path.clone());
                }
            }
            if page_complete
                && succeeded
                && let Ok(mut priority) = self.priorities.get_mut(owner)
                && priority
                    .path
                    .as_ref()
                    .is_some_and(|p| cursor.loaded.contains(p))
            {
                priority.path = None;
            }
            if queued {
                cursor.next_continuation = cursor.next_continuation.wrapping_add(1).max(1);
                let order = cursor.next_continuation;
                commands.spawn((
                    Name::new("git.branch.diff.continuation"),
                    BranchDiffContinuationOf(owner),
                    BranchDiffContinuation {
                        order,
                        paths: paths.to_vec(),
                        top_line: if succeeded {
                            top_line.saturating_add(loaded_lines)
                        } else {
                            top_line
                        },
                        document,
                    },
                ));
            }
            let _ = CursorAdvanced::from(&mut *cursor);
            BranchCursorHasUnloaded::from(&*cursor).0
        };
        queued || has_unloaded || self.has_continuations(owner, None)
    }

    pub(super) fn clear_continuations(&self, owner: Entity, commands: &mut Commands) {
        for (entity, parent, _) in &self.continuations {
            if parent.0 == owner {
                commands.entity(entity).despawn();
            }
        }
    }

    pub(super) fn park_to(&self, from: Entity, to: Entity, commands: &mut Commands) {
        if let Ok(source) = self.cursors.get(from) {
            let mut cursor = source.clone();
            cursor.in_flight.clear();
            cursor.next = 0;
            let _ = CursorAdvanced::from(&mut cursor);
            commands.entity(to).insert(cursor);
        }
        if let Ok(priority) = self.priorities.get(from) {
            commands.entity(to).insert(priority.clone());
        }
        for (_, parent, continuation) in &self.continuations {
            if parent.0 == from {
                commands.spawn((
                    Name::new("git.branch.diff.continuation"),
                    BranchDiffContinuationOf(to),
                    continuation.clone(),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests;
