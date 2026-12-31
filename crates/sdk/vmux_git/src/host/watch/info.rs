use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::task::Waker;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use vmux_path::PathIdentity;

use super::super::repository::Repository;
use super::super::runtime::GitTask;
use super::super::worktree::RepoInfo;
use super::WatchDirty;

#[derive(Clone, Copy)]
pub(super) struct RepoInfoEntryState {
    pub(super) loaded: bool,
    pub(super) dirty: bool,
    pub(super) branches_dirty: bool,
    pub(super) watch_attempted: bool,
    pub(super) last_accessed: Instant,
}

#[derive(Default)]
pub(super) struct RepoInfoIndex {
    pub(super) canonical: HashMap<PathBuf, PathBuf>,
    pub(super) repositories: HashMap<PathBuf, PathBuf>,
}

#[cfg(test)]
impl RepoInfoIndex {
    pub(super) fn entry_path(&mut self, path: &Path) -> PathBuf {
        Repository::from((self, path)).0
    }

    pub(super) fn remember_repository(
        &mut self,
        path: PathBuf,
        info: &RepoInfo,
    ) -> Option<PathBuf> {
        Repository::try_from((self, path, info))
            .ok()
            .map(|repo| repo.0)
    }
}

impl From<(&mut RepoInfoIndex, &Path)> for Repository {
    fn from((index, path): (&mut RepoInfoIndex, &Path)) -> Self {
        let requested = path.to_path_buf();
        let resolved = PathBuf::from(PathIdentity::resolve(path));
        if index.canonical.len() >= RepoInfoCache::CANONICAL_CAP
            && !index.canonical.contains_key(&requested)
        {
            index.canonical.clear();
        }
        index.canonical.insert(requested, resolved.clone());
        Self(
            index
                .repositories
                .get(&resolved)
                .cloned()
                .unwrap_or(resolved),
        )
    }
}

impl TryFrom<(&mut RepoInfoIndex, PathBuf, &RepoInfo)> for Repository {
    type Error = ();

    fn try_from((index, path, info): (&mut RepoInfoIndex, PathBuf, &RepoInfo)) -> Result<Self, ()> {
        let root = info.repo_root.clone();
        let entry = index
            .repositories
            .get(&root)
            .cloned()
            .unwrap_or_else(|| path.clone());
        let replaced = (entry != path).then_some(entry.clone());
        if replaced.is_some() {
            index.canonical.retain(|_, canonical| canonical != &path);
            index.repositories.retain(|_, entry| entry != &path);
        }
        index.canonical.insert(path.clone(), info.identity.clone());
        index.repositories.insert(path, entry.clone());
        index
            .repositories
            .insert(info.identity.clone(), entry.clone());
        index.repositories.entry(root).or_insert(entry);
        replaced.map(Self).ok_or(())
    }
}

#[derive(Default)]
pub struct RepoInfoStore {
    pub(super) entries: HashMap<PathBuf, RepoInfoEntryState>,
    pub(super) infos: HashMap<PathBuf, RepoInfo>,
    pub(super) pending_tasks: HashMap<PathBuf, GitTask<Option<RepoInfo>>>,
    pub(super) dirty: HashSet<PathBuf>,
    pub(super) pending: HashSet<PathBuf>,
    pub(super) index: RepoInfoIndex,
    pub(super) leases: HashMap<Entity, (HashSet<PathBuf>, bool)>,
    pub(super) maintenance_dirty: bool,
}

struct RepoInfoLookup(Option<RepoInfo>);

impl From<(&mut RepoInfoStore, PathBuf, bool)> for RepoInfoLookup {
    fn from((store, path, insert_missing): (&mut RepoInfoStore, PathBuf, bool)) -> Self {
        let now = Instant::now();
        if insert_missing && !store.entries.contains_key(&path) {
            if store.entries.len() >= RepoInfoCache::CACHE_CAPACITY {
                let leased: HashSet<_> =
                    store.leases.values().flat_map(|(p, _)| p.iter()).collect();
                let Some(expired) = store
                    .entries
                    .iter()
                    .filter(|(c, _)| !store.pending_tasks.contains_key(*c) && !leased.contains(c))
                    .min_by_key(|(_, e)| e.last_accessed)
                    .map(|(c, _)| c.clone())
                else {
                    return Self(None);
                };
                let _ = WatchDirty::from((&mut *store, expired.as_path()));
            }
            store.maintenance_dirty = true;
            store.dirty.insert(path.clone());
            store.entries.insert(
                path.clone(),
                RepoInfoEntryState {
                    loaded: false,
                    dirty: true,
                    branches_dirty: true,
                    watch_attempted: false,
                    last_accessed: now,
                },
            );
        }
        let Some(entry) = store.entries.get_mut(&path) else {
            return Self(None);
        };
        if insert_missing && entry.dirty && !store.pending_tasks.contains_key(&path) {
            store.dirty.insert(path.clone());
        }
        entry.last_accessed = now;
        Self(store.infos.get(&path).cloned())
    }
}

impl From<(&mut RepoInfoStore, &Path)> for WatchDirty {
    fn from((store, path): (&mut RepoInfoStore, &Path)) -> Self {
        let removed = store.entries.remove(path).is_some();
        store.infos.remove(path);
        store.pending_tasks.remove(path);
        store.dirty.remove(path);
        store.pending.remove(path);
        store
            .index
            .canonical
            .retain(|_, canonical| canonical != path);
        store.index.repositories.retain(|_, entry| entry != path);
        Self(removed)
    }
}

impl TryFrom<(&mut RepoInfoStore, Entity, &Path, bool)> for RepoInfo {
    type Error = ();

    fn try_from(
        (store, owner, path, active_only): (&mut RepoInfoStore, Entity, &Path, bool),
    ) -> Result<Self, ()> {
        let path = Repository::from((&mut store.index, path)).0;
        let lease = (HashSet::from([path.clone()]), active_only);
        if store.leases.get(&owner) != Some(&lease) {
            store.maintenance_dirty = true;
        }
        store.leases.insert(owner, lease);
        RepoInfoLookup::from((store, path, true)).0.ok_or(())
    }
}

impl TryFrom<(&RepoInfoStore, &Path)> for Repository {
    type Error = ();

    fn try_from((store, path): (&RepoInfoStore, &Path)) -> Result<Self, ()> {
        store
            .infos
            .values()
            .filter(|info| path.starts_with(&info.repo_root))
            .max_by_key(|info| info.repo_root.as_os_str().len())
            .map(|info| Self(<&Path>::from(info).to_path_buf()))
            .ok_or(())
    }
}

pub struct RepoInfoSnapshot(pub Option<RepoInfo>);

impl From<(&mut RepoInfoStore, &Path)> for RepoInfoSnapshot {
    fn from((store, path): (&mut RepoInfoStore, &Path)) -> Self {
        let entry = Repository::from((&mut store.index, path)).0;
        Self(RepoInfoLookup::from((store, entry, true)).0)
    }
}

pub struct RepoInfoCached(pub Option<RepoInfo>);

impl From<(&mut RepoInfoStore, &Path)> for RepoInfoCached {
    fn from((store, path): (&mut RepoInfoStore, &Path)) -> Self {
        let path = Repository::from((&mut store.index, path)).0;
        Self(RepoInfoLookup::from((store, path, false)).0)
    }
}

pub struct RepoInfoPathsObserved;

impl<I: IntoIterator<Item = PathBuf>> From<(&mut RepoInfoStore, Entity, I)>
    for RepoInfoPathsObserved
{
    fn from((store, owner, paths): (&mut RepoInfoStore, Entity, I)) -> Self {
        let mut observed = HashSet::new();
        for path in paths {
            observed.insert(Repository::from((&mut store.index, path.as_path())).0);
            if observed.len() >= RepoInfoCache::OWNER_PATH_LIMIT {
                break;
            }
        }
        let lease = (observed.clone(), true);
        if store.leases.get(&owner) != Some(&lease) {
            store.maintenance_dirty = true;
        }
        store.leases.insert(owner, lease);
        for path in observed {
            let _ = RepoInfoLookup::from((&mut *store, path, true));
        }
        Self
    }
}

pub struct RepoInfoLeaseReleased;

impl From<(&mut RepoInfoStore, Entity)> for RepoInfoLeaseReleased {
    fn from((store, owner): (&mut RepoInfoStore, Entity)) -> Self {
        if store.leases.remove(&owner).is_some() {
            store.maintenance_dirty = true;
        }
        Self
    }
}

#[derive(Component)]
pub struct RepoInfoCache {
    pub store: RepoInfoStore,
    pub(super) next_gc: Instant,
    pub(super) watch_cursor: usize,
    pub(super) wake: Option<Waker>,
}

impl RepoInfoCache {
    pub(super) const IDLE_TTL: Duration = Duration::from_secs(300);
    pub(super) const WATCH_RETRY_DELAY: Duration = Duration::from_secs(1);
    pub(super) const OWNER_PATH_LIMIT: usize = 256;
    pub(super) const CACHE_CAPACITY: usize = 1024;
    pub(super) const LOAD_BUDGET: usize = 16;
    pub(super) const WATCH_EVENT_LIMIT: usize = 8192;
    pub(super) const WATCH_DEBOUNCE: Duration = Duration::from_millis(500);
    pub(super) const WATCH_MAX_LATENCY: Duration = Duration::from_secs(2);
    pub(super) const WATCH_TARGET_LIMIT: usize = 128;
    pub(super) const CANONICAL_CAP: usize = 4096;
}

impl From<Option<Waker>> for RepoInfoCache {
    fn from(wake: Option<Waker>) -> Self {
        Self {
            store: RepoInfoStore {
                maintenance_dirty: true,
                ..Default::default()
            },
            next_gc: Instant::now() + Self::IDLE_TTL,
            watch_cursor: 0,
            wake,
        }
    }
}
