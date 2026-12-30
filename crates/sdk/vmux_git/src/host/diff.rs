use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use super::GitUpdateSet;
use super::job::DiffJob;
use super::repository::{BranchFilesCatalog, DiffSource as CachedDiffSource};
pub use crate::file_git::DiffSource;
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
pub(in crate::host) struct BranchDiffContinuationOf(pub(super) Entity);

#[derive(Component, Clone)]
pub(super) struct BranchDiffContinuation {
    order: u64,
    paths: Vec<Vec<u8>>,
    top_line: u32,
    document: Option<CachedDiffSource>,
}

impl BranchDiffCursor {
    const PATH_BATCH_SIZE: usize = 4;
}

impl From<BranchFilesCatalog> for BranchDiffCursor {
    fn from(catalog: BranchFilesCatalog) -> Self {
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
        for entry in cursor
            .catalog
            .0
            .files
            .get(cursor.next..)
            .unwrap_or_default()
        {
            if !cursor.loaded.contains(&entry.path_bytes)
                && !cursor.in_flight.contains(&entry.path_bytes)
            {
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
        while cursor
            .catalog
            .0
            .files
            .get(cursor.next)
            .is_some_and(|entry| {
                cursor.loaded.contains(&entry.path_bytes)
                    || cursor.in_flight.contains(&entry.path_bytes)
            })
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
            let Some(path) = cursor
                .catalog
                .0
                .files
                .get(cursor.next)
                .map(|entry| entry.path_bytes.clone())
            else {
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
            && let Some(index) = cursor
                .catalog
                .0
                .files
                .iter()
                .position(|entry| entry.path_bytes == path)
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
        job.branch_source = cursor.catalog.0.source.clone();
        job.branch_merge_base = cursor.catalog.0.merge_base.clone();
        Self
    }
}

impl
    From<(
        &GitDiffQuery,
        &BranchDiffCursor,
        Vec<Vec<u8>>,
        Option<CachedDiffSource>,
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
            Option<CachedDiffSource>,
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
            branch_source: cursor.catalog.0.source.clone(),
            branch_merge_base: cursor.catalog.0.merge_base.clone(),
            branch_top_line,
            branch_has_more,
            generation: query.generation,
            top_line,
            rows: PrefetchBudget::WINDOW_ROWS,
            content,
        }
    }
}

impl
    TryFrom<(
        Entity,
        &GitDiffQuery,
        &mut BranchDiffCursor,
        &mut BranchDiffPriority,
        &Query<'_, '_, (Entity, &BranchDiffContinuationOf, &BranchDiffContinuation)>,
        &[u8],
        u32,
        &mut Commands<'_, '_>,
    )> for DiffJob
{
    type Error = ();

    fn try_from(
        (owner, query, cursor, priority, continuations, path, top_line, commands): (
            Entity,
            &GitDiffQuery,
            &mut BranchDiffCursor,
            &mut BranchDiffPriority,
            &Query<'_, '_, (Entity, &BranchDiffContinuationOf, &BranchDiffContinuation)>,
            &[u8],
            u32,
            &mut Commands<'_, '_>,
        ),
    ) -> Result<Self, Self::Error> {
        let matched = continuations
            .iter()
            .filter(|(_, parent, continuation)| {
                parent.0 == owner && continuation.paths.iter().any(|p| p == path)
            })
            .min_by_key(|(_, _, continuation)| continuation.order)
            .map(|(entity, _, continuation)| (entity, continuation.clone()));
        let has_continuations = continuations.iter().any(|(_, parent, _)| parent.0 == owner);
        let index = cursor
            .catalog
            .0
            .files
            .iter()
            .position(|entry| entry.path_bytes == path)
            .ok_or(())?;
        if cursor.loaded.contains(path) || !cursor.in_flight.insert(path.to_vec()) {
            return Err(());
        }
        priority.path = Some(path.to_vec());
        priority.nearby = Some(index.saturating_add(1));
        if let Some((entity, continuation)) = matched {
            commands.entity(entity).despawn();
            cursor.in_flight.extend(continuation.paths.iter().cloned());
            return Ok(Self::from((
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
        Ok(Self::from((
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
}

impl
    From<(
        Entity,
        &GitDiffQuery,
        Option<&mut BranchDiffCursor>,
        Option<&mut BranchDiffPriority>,
        &Query<'_, '_, (Entity, &BranchDiffContinuationOf, &BranchDiffContinuation)>,
        u32,
        Option<String>,
        &mut Commands<'_, '_>,
    )> for DiffJob
{
    fn from(
        (owner, query, mut cursor, priority, continuations, top_line, content, commands): (
            Entity,
            &GitDiffQuery,
            Option<&mut BranchDiffCursor>,
            Option<&mut BranchDiffPriority>,
            &Query<'_, '_, (Entity, &BranchDiffContinuationOf, &BranchDiffContinuation)>,
            u32,
            Option<String>,
            &mut Commands<'_, '_>,
        ),
    ) -> Self {
        if let (Some(cursor), Some(priority)) = (cursor.as_deref_mut(), priority) {
            if let Some(path) = priority.path.clone()
                && let Ok(job) = Self::try_from((
                    owner,
                    query,
                    &mut *cursor,
                    &mut *priority,
                    continuations,
                    path.as_slice(),
                    top_line,
                    &mut *commands,
                ))
            {
                return job;
            }
            if let Some(mut index) = priority.nearby {
                loop {
                    let Some(path) = cursor
                        .catalog
                        .0
                        .files
                        .get(index)
                        .map(|entry| entry.path_bytes.clone())
                    else {
                        priority.nearby = None;
                        break;
                    };
                    index += 1;
                    priority.nearby = Some(index);
                    if let Ok(job) = Self::try_from((
                        owner,
                        query,
                        &mut *cursor,
                        &mut *priority,
                        continuations,
                        path.as_slice(),
                        top_line,
                        &mut *commands,
                    )) {
                        return job;
                    }
                }
            }
        }
        let next_continuation = continuations
            .iter()
            .filter(|(_, parent, _)| parent.0 == owner)
            .min_by_key(|(_, _, continuation)| continuation.order)
            .map(|(entity, _, continuation)| (entity, continuation.clone()));
        if let Some((entity, continuation)) = next_continuation
            && let Some(cursor) = cursor.as_deref_mut()
        {
            commands.entity(entity).despawn();
            cursor.in_flight.extend(continuation.paths.iter().cloned());
            return Self::from((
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
        let has_continuations = continuations.iter().any(|(_, parent, _)| parent.0 == owner);
        if let Some(cursor) = cursor {
            let mut paths = Vec::with_capacity(BranchDiffCursor::PATH_BATCH_SIZE);
            let _ = CursorBatchReady::from((&mut *cursor, &mut paths));
            if !paths.is_empty() {
                let has_more = BranchCursorHasUnloaded::from(&*cursor).0 || has_continuations;
                return Self::from((query, &*cursor, paths, None, 0, has_more, top_line, content));
            }
        }
        Self::from((query, top_line, content))
    }
}

#[derive(Clone, Copy)]
pub(in crate::host) struct BranchDiffCompletion(pub(in crate::host) bool);

impl
    From<(
        Entity,
        Option<&mut BranchDiffCursor>,
        Option<&mut BranchDiffPriority>,
        &Query<'_, '_, (Entity, &BranchDiffContinuationOf)>,
        &[Vec<u8>],
        (u32, u32, bool, bool),
        Option<CachedDiffSource>,
        &mut Commands<'_, '_>,
    )> for BranchDiffCompletion
{
    fn from(
        (
            owner,
            cursor,
            priority,
            continuations,
            paths,
            (top_line, loaded_lines, page_complete, succeeded),
            document,
            commands,
        ): (
            Entity,
            Option<&mut BranchDiffCursor>,
            Option<&mut BranchDiffPriority>,
            &Query<'_, '_, (Entity, &BranchDiffContinuationOf)>,
            &[Vec<u8>],
            (u32, u32, bool, bool),
            Option<CachedDiffSource>,
            &mut Commands<'_, '_>,
        ),
    ) -> Self {
        let queued = !succeeded || !page_complete;
        let Some(cursor) = cursor else {
            return Self(false);
        };
        for path in paths {
            cursor.in_flight.remove(path);
            if succeeded && page_complete {
                cursor.loaded.insert(path.clone());
            }
        }
        if page_complete
            && succeeded
            && let Some(priority) = priority
            && priority
                .path
                .as_ref()
                .is_some_and(|path| cursor.loaded.contains(path))
        {
            priority.path = None;
        }
        if queued {
            cursor.next_continuation = cursor.next_continuation.wrapping_add(1).max(1);
            commands.spawn((
                Name::new("git.branch.diff.continuation"),
                BranchDiffContinuationOf(owner),
                BranchDiffContinuation {
                    order: cursor.next_continuation,
                    paths: paths.to_vec(),
                    top_line: top_line.saturating_add(if succeeded { loaded_lines } else { 0 }),
                    document,
                },
            ));
        }
        let _ = CursorAdvanced::from(&mut *cursor);
        let has_unloaded = BranchCursorHasUnloaded::from(&*cursor).0;
        let has_continuations = continuations.iter().any(|(_, parent)| parent.0 == owner);
        Self(queued || has_unloaded || has_continuations)
    }
}

pub(in crate::host) struct ParkBranchDiff {
    pub(in crate::host) from: Entity,
    pub(in crate::host) to: Entity,
}

impl Command for ParkBranchDiff {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Some(source) = world.get::<BranchDiffCursor>(self.from) {
            let mut cursor = source.clone();
            cursor.in_flight.clear();
            cursor.next = 0;
            let _ = CursorAdvanced::from(&mut cursor);
            if let Ok(mut target) = world.get_entity_mut(self.to) {
                target.insert(cursor);
            }
        }
        if let Some(priority) = world.get::<BranchDiffPriority>(self.from).cloned()
            && let Ok(mut target) = world.get_entity_mut(self.to)
        {
            target.insert(priority);
        }
        let continuations: Vec<BranchDiffContinuation> = world
            .query::<(&BranchDiffContinuationOf, &BranchDiffContinuation)>()
            .iter(world)
            .filter(|(parent, _)| parent.0 == self.from)
            .map(|(_, continuation)| continuation.clone())
            .collect();
        for continuation in continuations {
            world.spawn((
                Name::new("git.branch.diff.continuation"),
                BranchDiffContinuationOf(self.to),
                continuation,
            ));
        }
    }
}

#[cfg(test)]
mod tests;
