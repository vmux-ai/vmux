use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::PagePresented;
use vmux_ecs::time::Deadline;

use super::super::repository::Repository;
use super::super::runtime::Runtime;
use super::super::worktree::RepoInfo;
use super::deadline::RepoInfoMaintenanceDeadline;
use super::info::RepoInfoCache;
use super::{GitWatch, WatchDirty, WatchPhaseSet};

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

const REPO_INFO_WATCH_BUDGET: usize = 4;

fn maintenance_needed(
    repo_info: Single<&RepoInfoCache>,
    active: Query<(), Or<(Added<PagePresented>, Added<vmux_ecs::KeyboardOwner>)>>,
    mut removed_presented: RemovedComponents<PagePresented>,
    mut removed_focused: RemovedComponents<vmux_ecs::KeyboardOwner>,
) -> bool {
    repo_info.store.maintenance_dirty
        || Instant::now() >= repo_info.next_gc
        || !active.is_empty()
        || removed_presented.read().next().is_some()
        || removed_focused.read().next().is_some()
}

fn start_loads(mut repo_info: Single<&mut RepoInfoCache>, runtime: Res<Runtime>) {
    let repo_info = repo_info.bypass_change_detection();
    let wake = repo_info.wake.clone();
    let paths = repo_info
        .store
        .dirty
        .iter()
        .take(RepoInfoCache::LOAD_BUDGET)
        .cloned()
        .collect::<Vec<_>>();
    let mut started = 0usize;
    for path in paths {
        repo_info.store.dirty.remove(&path);
        if repo_info.store.pending_tasks.contains_key(&path) {
            continue;
        }
        let Some(&entry) = repo_info.store.entries.get(&path) else {
            continue;
        };
        if !entry.dirty && entry.loaded {
            continue;
        }
        let wake = wake.clone();
        let refresh_branches = entry.branches_dirty;
        let cached_branches = if refresh_branches {
            None
        } else {
            repo_info
                .store
                .infos
                .get(&path)
                .map(|info| info.branches.clone())
        };
        let task_path = path.clone();
        let Ok(task) = crate::GitTask::try_from((&runtime.background, wake, move || {
            RepoInfo::try_from((task_path.as_path(), cached_branches)).ok()
        })) else {
            repo_info.store.dirty.insert(path);
            continue;
        };
        if let Some(entry) = repo_info.store.entries.get_mut(&path) {
            entry.dirty = false;
            entry.branches_dirty &= !refresh_branches;
        }
        repo_info.store.pending_tasks.insert(path.clone(), task);
        repo_info.store.pending.insert(path);
        started += 1;
    }
    if started > 0
        && !repo_info.store.dirty.is_empty()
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
        let paths = repo_info.store.pending.iter().cloned().collect::<Vec<_>>();
        for path in paths {
            let Some(task) = repo_info.store.pending_tasks.get_mut(&path) else {
                repo_info.store.pending.remove(&path);
                continue;
            };
            let Some(output) = task.next() else {
                continue;
            };
            completed = true;
            repo_info.store.pending_tasks.remove(&path);
            repo_info.store.pending.remove(&path);
            let Some(entry) = repo_info.store.entries.get_mut(&path) else {
                continue;
            };
            let info = output.unwrap_or(None);
            changed |= repo_info.store.infos.get(&path) != info.as_ref();
            match info {
                Some(info) => {
                    repositories.push((path.clone(), info.clone()));
                    repo_info.store.infos.insert(path.clone(), info);
                }
                None => {
                    repo_info.store.infos.remove(&path);
                }
            }
            entry.loaded = true;
            entry.watch_attempted = false;
            if entry.dirty {
                repo_info.store.dirty.insert(path);
            }
        }
        (changed, repositories, completed)
    };
    let store = &mut repo_info.bypass_change_detection().store;
    for (path, info) in repositories {
        if let Ok(Repository(canonical)) =
            Repository::try_from((&mut store.index, path.clone(), &info))
        {
            for (lease_paths, _) in store.leases.values_mut() {
                if lease_paths.remove(&path) {
                    lease_paths.insert(canonical.clone());
                    store.maintenance_dirty = true;
                }
            }
            store.entries.remove(&path);
            store.infos.remove(&path);
            store.pending_tasks.remove(&path);
            store.dirty.remove(&path);
            store.pending.remove(&path);
        }
    }
    if changed {
        repo_info.set_changed();
    }
    if completed {
        repo_info.bypass_change_detection().store.maintenance_dirty = true;
    }
}

struct RepoInfoDeadlineUpdate {
    cache_entity: Entity,
    empty: bool,
    next_gc: Instant,
}

impl Command for RepoInfoDeadlineUpdate {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Ok(mut entity) = world.get_entity_mut(self.cache_entity) else {
            return;
        };
        if self.empty {
            entity.remove::<Deadline<RepoInfoMaintenanceDeadline>>();
            return;
        }
        entity.insert(Deadline::<RepoInfoMaintenanceDeadline>::from(self.next_gc));
    }
}

fn sync_leases(
    watch: Option<NonSendMut<GitWatch>>,
    mut repo_info: Single<(Entity, &mut RepoInfoCache)>,
    entities: Query<(), ()>,
    active_owners: Query<(), Or<(With<PagePresented>, With<vmux_ecs::KeyboardOwner>)>>,
    mut commands: Commands,
) {
    let (cache_entity, ref mut repo_info) = *repo_info;
    let repo_info = repo_info.bypass_change_detection();
    let now = Instant::now();
    repo_info.store.leases.retain(|owner, (_, active_only)| {
        entities.contains(*owner) && (!*active_only || active_owners.contains(*owner))
    });
    let active = repo_info
        .store
        .leases
        .values()
        .flat_map(|(paths, _)| paths.iter().cloned())
        .collect::<HashSet<_>>();
    let inactive: Vec<_> = repo_info
        .store
        .entries
        .iter()
        .filter(|(path, entry)| {
            !repo_info.store.pending_tasks.contains_key(*path)
                && !active.contains(*path)
                && now.saturating_duration_since(entry.last_accessed) >= RepoInfoCache::IDLE_TTL
        })
        .map(|(path, _)| path.clone())
        .collect();
    let mut retry_watch = false;
    let mut pending_watch = false;
    if let Some(mut watch) = watch {
        let _ = WatchDirty::from((&mut *watch, &mut *repo_info, &active));
        for path in &inactive {
            if let Some(targets) = watch.repo_info_subscriptions.remove(path) {
                let _ = WatchDirty::from((&mut *watch, targets.as_slice(), Some(path.as_path())));
            }
            let _ = WatchDirty::from((&mut repo_info.store, path.as_path()));
        }
        let mut paths: Vec<PathBuf> = repo_info
            .store
            .entries
            .iter()
            .filter_map(|(path, entry)| {
                (active.contains(path) && entry.loaded && !entry.watch_attempted)
                    .then_some(path.clone())
            })
            .collect();
        pending_watch = paths.len() > REPO_INFO_WATCH_BUDGET;
        if !paths.is_empty() {
            let start = repo_info.watch_cursor % paths.len();
            paths.rotate_left(start);
            repo_info.watch_cursor = start + REPO_INFO_WATCH_BUDGET;
        }
        for path in paths.into_iter().take(REPO_INFO_WATCH_BUDGET) {
            let info = repo_info.store.infos.get(&path).cloned();
            let subscribed = WatchDirty::from((&mut *watch, path.as_path(), info.as_ref())).0;
            if let Some(entry) = repo_info.store.entries.get_mut(&path) {
                entry.watch_attempted = subscribed;
            }
            retry_watch |= !subscribed;
        }
    } else {
        for path in &inactive {
            let _ = WatchDirty::from((&mut repo_info.store, path.as_path()));
        }
    }
    repo_info.next_gc = repo_info
        .store
        .entries
        .iter()
        .filter(|(path, _)| {
            !active.contains(*path) && !repo_info.store.pending_tasks.contains_key(*path)
        })
        .map(|(_, entry)| entry.last_accessed + RepoInfoCache::IDLE_TTL)
        .min()
        .unwrap_or(now + RepoInfoCache::IDLE_TTL);
    if retry_watch {
        repo_info.next_gc = repo_info
            .next_gc
            .min(now + RepoInfoCache::WATCH_RETRY_DELAY);
    }
    if pending_watch && !retry_watch {
        repo_info.next_gc = repo_info.next_gc.min(now + Duration::from_millis(16));
    }
    repo_info.store.maintenance_dirty = false;
    commands.queue(RepoInfoDeadlineUpdate {
        cache_entity,
        empty: repo_info.store.entries.is_empty(),
        next_gc: repo_info.next_gc,
    });
}

#[cfg(test)]
mod tests;
