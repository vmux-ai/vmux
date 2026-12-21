use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::PagePresented;
use vmux_ecs::time::Deadline;
use vmux_path::PathIdentity;

use super::super::runtime::GitRuntime;
use super::super::worktree::RepoInfo;
use super::deadline::RepoInfoMaintenanceDeadline;
use super::info::{RepoInfoCache, RepoInfoCacheMut, RepoInfoCacheOps};
use super::{GitWatch, WatchPhaseSet};

pub(super) struct RepoInfoPlugin;

impl Plugin for RepoInfoPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (poll_loads, start_loads)
                .chain()
                .in_set(WatchPhaseSet::RepoInfo),
        )
        .add_systems(PostUpdate, sync_leases.run_if(maintenance_needed));
    }
}

type ActiveOwner = Or<(With<PagePresented>, With<vmux_ecs::KeyboardOwner>)>;
type ActivatedOwner = Or<(Added<PagePresented>, Added<vmux_ecs::KeyboardOwner>)>;

const REPO_INFO_WATCH_BUDGET: usize = 4;

impl RepoInfoCacheMut<'_> {
    pub(super) fn evict_inactive(&mut self, watch: &mut GitWatch, active: &HashSet<PathBuf>) {
        let mut inactive = Vec::new();
        for (path, entry) in &self.0.entries {
            if entry.pending.is_none()
                && !active.contains(path)
                && entry.last_accessed.elapsed() >= RepoInfoCache::IDLE_TTL
            {
                inactive.push(path.clone());
            }
        }
        for path in inactive {
            if let Some(targets) = watch.repo_info_subscriptions.remove(&path) {
                watch.remove_repo_info_owner(&path, &targets);
                watch.release_targets(&targets);
            }
            self.remove(&path);
        }
    }

    pub(super) fn canonical_path(&mut self, path: &Path) -> PathBuf {
        if let Some(known) = self.0.canonical.get(path) {
            return known.clone();
        }
        if self.0.canonical.len() >= RepoInfoCache::CANONICAL_CAP {
            self.0.canonical.clear();
        }
        let resolved = PathBuf::from(PathIdentity::lexical(path));
        self.0
            .canonical
            .insert(path.to_path_buf(), resolved.clone());
        resolved
    }

    pub(super) fn invalidate(&mut self, path: &Path, branches_dirty: bool) {
        if let Some(entry) = self.0.entries.get_mut(path) {
            entry.dirty = true;
            entry.branches_dirty |= branches_dirty;
            if entry.pending.is_none() {
                self.0.dirty.insert(path.to_path_buf());
            }
        }
    }

    pub(super) fn remove(&mut self, path: &Path) {
        self.0.entries.remove(path);
        self.0.dirty.remove(path);
        self.0.pending.remove(path);
        self.0.canonical.retain(|_, canonical| canonical != path);
        self.0.repositories.retain(|_, entry| entry != path);
    }

    fn schedule_next_gc(&mut self, active: &HashSet<PathBuf>, now: Instant) {
        self.0.next_gc = self
            .0
            .entries
            .iter()
            .filter(|(path, entry)| !active.contains(*path) && entry.pending.is_none())
            .map(|(_, entry)| entry.last_accessed + RepoInfoCache::IDLE_TTL)
            .min()
            .unwrap_or(now + RepoInfoCache::IDLE_TTL);
    }
}

fn maintenance_needed(
    repo_info: Single<&RepoInfoCache>,
    active: Query<(), ActivatedOwner>,
    mut removed_presented: RemovedComponents<PagePresented>,
    mut removed_focused: RemovedComponents<vmux_ecs::KeyboardOwner>,
) -> bool {
    RepoInfoCacheOps(&repo_info).maintenance_needed(Instant::now())
        || !active.is_empty()
        || removed_presented.read().next().is_some()
        || removed_focused.read().next().is_some()
}

fn start_loads(mut repo_info: Single<&mut RepoInfoCache>, runtime: Res<GitRuntime>) {
    let repo_info = repo_info.bypass_change_detection();
    let wake = repo_info.wake.clone();
    let paths = repo_info
        .dirty
        .iter()
        .take(RepoInfoCache::LOAD_BUDGET)
        .cloned()
        .collect::<Vec<_>>();
    let mut started = 0usize;
    for path in paths {
        repo_info.dirty.remove(&path);
        let Some(entry) = repo_info.entries.get_mut(&path) else {
            continue;
        };
        if entry.pending.is_some() || (!entry.dirty && entry.loaded) {
            continue;
        }
        let wake = wake.clone();
        let refresh_branches = entry.branches_dirty;
        let cached_branches = if refresh_branches {
            None
        } else {
            entry.info.as_ref().map(|info| info.branches.clone())
        };
        let task_path = path.clone();
        let Some(task) = crate::GitRuntimeOps(&runtime).spawn_background(wake, move || {
            RepoInfo::read_with_branches(&task_path, cached_branches)
        }) else {
            repo_info.dirty.insert(path);
            continue;
        };
        entry.dirty = false;
        entry.branches_dirty &= !refresh_branches;
        entry.pending = Some(task);
        repo_info.pending.insert(path);
        started += 1;
    }
    if started > 0
        && !repo_info.dirty.is_empty()
        && let Some(wake) = wake.as_ref()
    {
        wake.wake_by_ref();
    }
}

fn poll_loads(mut repo_info: Single<&mut RepoInfoCache>) {
    let (changed, repositories, completed) = {
        let repo_info = repo_info.bypass_change_detection();
        let mut changed = false;
        let mut completed = false;
        let mut repositories = Vec::new();
        let paths = repo_info.pending.iter().cloned().collect::<Vec<_>>();
        for path in paths {
            let Some(entry) = repo_info.entries.get_mut(&path) else {
                repo_info.pending.remove(&path);
                continue;
            };
            let Some(task) = entry.pending.as_mut() else {
                repo_info.pending.remove(&path);
                continue;
            };
            let Some(output) = task.poll() else {
                continue;
            };
            completed = true;
            let info = output.unwrap_or(None);
            changed |= entry.info != info;
            entry.info = info;
            entry.loaded = true;
            entry.watch_attempted = false;
            entry.pending = None;
            repo_info.pending.remove(&path);
            if entry.dirty {
                repo_info.dirty.insert(path.clone());
            }
            if let Some(info) = entry.info.as_ref() {
                repositories.push((path, info.clone()));
            }
        }
        (changed, repositories, completed)
    };
    for (path, info) in repositories {
        RepoInfoCacheMut(&mut repo_info).remember_repository(path, &info);
    }
    if changed {
        repo_info.set_changed();
    }
    if completed {
        repo_info.bypass_change_detection().maintenance_dirty = true;
    }
}

#[derive(SystemParam)]
struct RepoInfoDeadline<'w, 's> {
    commands: Commands<'w, 's>,
}

impl RepoInfoDeadline<'_, '_> {
    fn schedule(&mut self, cache_entity: Entity, repo_info: &RepoInfoCache) {
        if repo_info.entries.is_empty() {
            self.commands
                .entity(cache_entity)
                .try_remove::<Deadline<RepoInfoMaintenanceDeadline>>();
            return;
        }
        self.commands
            .entity(cache_entity)
            .try_insert(Deadline::<RepoInfoMaintenanceDeadline>::at(
                repo_info.next_gc,
            ));
    }
}

fn sync_leases(
    watch: Option<NonSendMut<GitWatch>>,
    mut repo_info: Single<(Entity, &mut RepoInfoCache)>,
    entities: Query<(), ()>,
    active_owners: Query<(), ActiveOwner>,
    mut deadline: RepoInfoDeadline,
) {
    let (cache_entity, ref mut repo_info) = *repo_info;
    let repo_info = repo_info.bypass_change_detection();
    let now = Instant::now();
    repo_info.leases.retain(|owner, lease| {
        entities.contains(*owner) && (!lease.active_only || active_owners.contains(*owner))
    });
    let active = repo_info
        .leases
        .values()
        .flat_map(|lease| lease.paths.iter().cloned())
        .collect::<HashSet<_>>();
    let Some(mut watch) = watch else {
        let inactive: Vec<_> = repo_info
            .entries
            .iter()
            .filter(|(path, entry)| {
                entry.pending.is_none()
                    && !active.contains(*path)
                    && now.saturating_duration_since(entry.last_accessed) >= RepoInfoCache::IDLE_TTL
            })
            .map(|(path, _)| path.clone())
            .collect();
        for path in inactive {
            RepoInfoCacheMut(repo_info).remove(&path);
        }
        RepoInfoCacheMut(repo_info).schedule_next_gc(&active, now);
        repo_info.maintenance_dirty = false;
        deadline.schedule(cache_entity, repo_info);
        return;
    };
    watch.release_inactive_repo_info(repo_info, &active);
    RepoInfoCacheMut(repo_info).evict_inactive(&mut watch, &active);
    let mut paths: Vec<PathBuf> = repo_info
        .entries
        .iter()
        .filter_map(|(path, entry)| {
            (active.contains(path) && entry.loaded && !entry.watch_attempted)
                .then_some(path.clone())
        })
        .collect();
    let mut retry_watch = false;
    let pending_watch = paths.len() > REPO_INFO_WATCH_BUDGET;
    if !paths.is_empty() {
        let start = repo_info.watch_cursor % paths.len();
        paths.rotate_left(start);
        repo_info.watch_cursor = start + REPO_INFO_WATCH_BUDGET;
    }
    for path in paths.into_iter().take(REPO_INFO_WATCH_BUDGET) {
        let info = repo_info
            .entries
            .get(&path)
            .and_then(|entry| entry.info.clone());
        let subscribed = watch.subscribe_repo_info(&path, info.as_ref());
        if let Some(entry) = repo_info.entries.get_mut(&path) {
            entry.watch_attempted = subscribed;
        }
        retry_watch |= !subscribed;
    }
    RepoInfoCacheMut(repo_info).schedule_next_gc(&active, now);
    if retry_watch {
        repo_info.next_gc = repo_info
            .next_gc
            .min(now + RepoInfoCache::WATCH_RETRY_DELAY);
    }
    if pending_watch && !retry_watch {
        repo_info.next_gc = repo_info.next_gc.min(now + Duration::from_millis(16));
    }
    repo_info.maintenance_dirty = false;
    deadline.schedule(cache_entity, repo_info);
}

#[cfg(test)]
mod tests;
