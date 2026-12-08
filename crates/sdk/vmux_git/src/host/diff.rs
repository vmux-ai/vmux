use std::collections::HashSet;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use super::GitUpdateSet;
use super::job::DiffJob;
use super::repository::{BranchFilesCatalog, DiffSource};
use branch_files::BranchFilesPlugin;
pub(super) use branch_files::{
    GitBranchFilesQuery, GitBranchFilesQueryMut, GitBranchFilesQueryOps,
};
use requests::DiffRequestsPlugin;
pub(super) use requests::{
    FileDiffRefresh, GitDiffQuery, GitDiffQueryMut, GitDiffQueryOps, PendingGitDiff,
    PendingGitDiffSeek, PrefetchBudget, PrefetchBudgetMut,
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

struct BranchDiffCursorOps<'a>(&'a BranchDiffCursor);

impl BranchDiffCursorOps<'_> {
    fn path_for_label(&self, label: &str) -> Option<Vec<u8>> {
        for index in 0..self.0.catalog.len() {
            let path = self.0.catalog.path(index)?;
            if String::from_utf8_lossy(path) == label {
                return Some(path.to_vec());
            }
        }
        None
    }

    fn has_unloaded(&self) -> bool {
        for index in self.0.next..self.0.catalog.len() {
            if self.0.catalog.path(index).is_some_and(|path| {
                !self.0.loaded.contains(path) && !self.0.in_flight.contains(path)
            }) {
                return true;
            }
        }
        false
    }

    fn parked(&self) -> BranchDiffCursor {
        let mut cursor = self.0.clone();
        cursor.in_flight.clear();
        cursor.next = 0;
        BranchDiffCursorMut(&mut cursor).advance();
        cursor
    }
}

struct BranchDiffCursorMut<'a>(&'a mut BranchDiffCursor);

impl BranchDiffCursorMut<'_> {
    fn advance(&mut self) {
        while self.0.next < self.0.catalog.len()
            && self
                .0
                .catalog
                .path(self.0.next)
                .is_some_and(|path| self.0.loaded.contains(path) || self.0.in_flight.contains(path))
        {
            self.0.next += 1;
        }
    }

    fn take_catalog_paths(&mut self) -> Vec<Vec<u8>> {
        let mut paths = Vec::with_capacity(BranchDiffCursor::PATH_BATCH_SIZE);
        while paths.len() < BranchDiffCursor::PATH_BATCH_SIZE {
            self.advance();
            let Some(path) = self.0.catalog.path(self.0.next).map(<[u8]>::to_vec) else {
                break;
            };
            self.0.next += 1;
            if self.0.in_flight.insert(path.clone()) {
                paths.push(path);
            }
        }
        self.advance();
        paths
    }

    fn take_initial(&mut self, priority: &mut BranchDiffPriority) -> (Vec<Vec<u8>>, bool) {
        if let Some(path) = priority.path.clone()
            && let Some(index) = self.0.catalog.position(&path)
            && !self.0.loaded.contains(&path)
            && self.0.in_flight.insert(path.clone())
        {
            priority.nearby = Some(index.saturating_add(1));
            self.advance();
            return (vec![path], BranchDiffCursorOps(self.0).has_unloaded());
        }
        let paths = self.take_catalog_paths();
        let has_more = !paths.is_empty() && BranchDiffCursorOps(self.0).has_unloaded();
        (paths, has_more)
    }

    fn allocate_continuation_order(&mut self) -> u64 {
        self.0.next_continuation = self.0.next_continuation.wrapping_add(1).max(1);
        self.0.next_continuation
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

impl BranchDiffs<'_, '_> {
    fn has_continuations(&self, owner: Entity, excluding: Option<Entity>) -> bool {
        self.continuations
            .iter()
            .any(|(entity, parent, _)| parent.0 == owner && Some(entity) != excluding)
    }

    fn next_continuation(&self, owner: Entity) -> Option<(Entity, BranchDiffContinuation)> {
        let mut best: Option<(Entity, &BranchDiffContinuation)> = None;
        for (entity, parent, continuation) in &self.continuations {
            if parent.0 != owner {
                continue;
            }
            if best.is_none_or(|(_, current)| continuation.order < current.order) {
                best = Some((entity, continuation));
            }
        }
        best.map(|(entity, continuation)| (entity, continuation.clone()))
    }

    fn matching_continuation(
        &self,
        owner: Entity,
        path: &[u8],
    ) -> Option<(Entity, BranchDiffContinuation)> {
        let mut best: Option<(Entity, &BranchDiffContinuation)> = None;
        for (entity, parent, continuation) in &self.continuations {
            if parent.0 != owner || !continuation.paths.iter().any(|candidate| candidate == path) {
                continue;
            }
            if best.is_none_or(|(_, current)| continuation.order < current.order) {
                best = Some((entity, continuation));
            }
        }
        best.map(|(entity, continuation)| (entity, continuation.clone()))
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
            return Some(GitDiffQueryOps(query).diff_job(
                continuation.paths,
                continuation.document,
                cursor.catalog.source().to_path_buf(),
                cursor.catalog.merge_base().to_string(),
                continuation.top_line,
                true,
                top_line,
                None,
            ));
        }
        let has_more = BranchDiffCursorOps(&cursor).has_unloaded() || has_continuations;
        Some(GitDiffQueryOps(query).diff_job(
            vec![path.to_vec()],
            None,
            cursor.catalog.source().to_path_buf(),
            cursor.catalog.merge_base().to_string(),
            0,
            has_more,
            top_line,
            None,
        ))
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
        if let Some(path) = self
            .priorities
            .get(owner)
            .ok()
            .and_then(|priority| priority.path.clone())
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
            return GitDiffQueryOps(query).diff_job(
                continuation.paths,
                continuation.document,
                cursor.catalog.source().to_path_buf(),
                cursor.catalog.merge_base().to_string(),
                continuation.top_line,
                true,
                top_line,
                content,
            );
        }
        let has_continuations = self.has_continuations(owner, None);
        if let Ok(mut cursor) = self.cursors.get_mut(owner) {
            let paths = BranchDiffCursorMut(&mut cursor).take_catalog_paths();
            if !paths.is_empty() {
                let has_more = BranchDiffCursorOps(&cursor).has_unloaded() || has_continuations;
                return GitDiffQueryOps(query).diff_job(
                    paths,
                    None,
                    cursor.catalog.source().to_path_buf(),
                    cursor.catalog.merge_base().to_string(),
                    0,
                    has_more,
                    top_line,
                    content,
                );
            }
        }
        GitDiffQueryOps(query).diff_job(
            Vec::new(),
            None,
            PathBuf::new(),
            String::new(),
            0,
            false,
            top_line,
            content,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn complete(
        &mut self,
        owner: Entity,
        paths: &[Vec<u8>],
        top_line: u32,
        loaded_lines: u32,
        page_complete: bool,
        succeeded: bool,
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
                    .is_some_and(|path| cursor.loaded.contains(path))
            {
                priority.path = None;
            }
            if queued {
                let order = BranchDiffCursorMut(&mut cursor).allocate_continuation_order();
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
            BranchDiffCursorMut(&mut cursor).advance();
            BranchDiffCursorOps(&cursor).has_unloaded()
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
        if let Ok(cursor) = self.cursors.get(from) {
            commands
                .entity(to)
                .insert(BranchDiffCursorOps(cursor).parked());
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
