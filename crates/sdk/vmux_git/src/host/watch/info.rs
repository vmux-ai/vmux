use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::task::Waker;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use vmux_path::PathIdentity;

use super::super::runtime::GitTask;
use super::super::worktree::RepoInfo;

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

impl RepoInfoIndex {
    pub(super) fn entry_path(&mut self, path: &Path) -> PathBuf {
        let requested = path.to_path_buf();
        let path = PathBuf::from(PathIdentity::resolve(path));
        if self.canonical.len() >= RepoInfoCache::CANONICAL_CAP
            && !self.canonical.contains_key(&requested)
        {
            self.canonical.clear();
        }
        self.canonical.insert(requested, path.clone());
        self.repositories.get(&path).cloned().unwrap_or(path)
    }

    pub(super) fn canonical_path(&mut self, path: &Path) -> PathBuf {
        if let Some(known) = self.canonical.get(path) {
            return known.clone();
        }
        if self.canonical.len() >= RepoInfoCache::CANONICAL_CAP {
            self.canonical.clear();
        }
        let resolved = PathBuf::from(PathIdentity::lexical(path));
        self.canonical.insert(path.to_path_buf(), resolved.clone());
        resolved
    }

    pub(super) fn remember_repository(
        &mut self,
        path: PathBuf,
        info: &RepoInfo,
    ) -> Option<PathBuf> {
        let root = info.repo_root.clone();
        let entry = self
            .repositories
            .get(&root)
            .cloned()
            .unwrap_or_else(|| path.clone());
        let replaced = (entry != path).then_some(entry.clone());
        if replaced.is_some() {
            self.canonical.retain(|_, canonical| canonical != &path);
            self.repositories.retain(|_, entry| entry != &path);
        }
        self.canonical.insert(path.clone(), info.identity.clone());
        self.repositories.insert(path, entry.clone());
        self.repositories
            .insert(info.identity.clone(), entry.clone());
        self.repositories.entry(root).or_insert(entry);
        replaced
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
                store.remove(&expired);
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

impl RepoInfoStore {
    pub fn observe(&mut self, owner: Entity, path: &Path) -> Option<RepoInfo> {
        let path = self.index.entry_path(path);
        let lease = (HashSet::from([path.clone()]), false);
        if self.leases.get(&owner) != Some(&lease) {
            self.maintenance_dirty = true;
        }
        self.leases.insert(owner, lease);
        RepoInfoLookup::from((self, path, true)).0
    }

    pub fn observe_active(&mut self, owner: Entity, path: &Path) -> Option<RepoInfo> {
        let path = self.index.entry_path(path);
        let lease = (HashSet::from([path.clone()]), true);
        if self.leases.get(&owner) != Some(&lease) {
            self.maintenance_dirty = true;
        }
        self.leases.insert(owner, lease);
        RepoInfoLookup::from((self, path, true)).0
    }

    pub fn snapshot(&mut self, path: &Path) -> Option<RepoInfo> {
        let entry = self.index.entry_path(path);
        RepoInfoLookup::from((self, entry, true)).0
    }

    pub fn cached(&mut self, path: &Path) -> Option<RepoInfo> {
        let path = self.index.entry_path(path);
        RepoInfoLookup::from((self, path, false)).0
    }

    pub fn observe_active_paths(
        &mut self,
        owner: Entity,
        paths: impl IntoIterator<Item = PathBuf>,
    ) {
        let mut observed = HashSet::new();
        for path in paths {
            observed.insert(self.index.entry_path(&path));
            if observed.len() >= RepoInfoCache::OWNER_PATH_LIMIT {
                break;
            }
        }
        let lease = (observed.clone(), true);
        if self.leases.get(&owner) != Some(&lease) {
            self.maintenance_dirty = true;
        }
        self.leases.insert(owner, lease);
        for path in observed {
            let _ = RepoInfoLookup::from((&mut *self, path, true));
        }
    }

    pub fn release(&mut self, owner: Entity) {
        if self.leases.remove(&owner).is_some() {
            self.maintenance_dirty = true;
        }
    }

    pub fn cached_main_worktree_root(&self, path: &Path) -> Option<PathBuf> {
        self.infos
            .values()
            .filter(|info| path.starts_with(&info.repo_root))
            .max_by_key(|info| info.repo_root.as_os_str().len())
            .map(|info| info.main_worktree_root().to_path_buf())
    }

    pub(super) fn remove(&mut self, path: &Path) {
        self.entries.remove(path);
        self.infos.remove(path);
        self.pending_tasks.remove(path);
        self.dirty.remove(path);
        self.pending.remove(path);
        self.index
            .canonical
            .retain(|_, canonical| canonical != path);
        self.index.repositories.retain(|_, entry| entry != path);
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

    pub(super) fn new(wake: Option<Waker>) -> Self {
        Self {
            store: RepoInfoStore {
                maintenance_dirty: true,
                ..Default::default()
            },
            next_gc: Instant::now() + RepoInfoCache::IDLE_TTL,
            watch_cursor: 0,
            wake,
        }
    }
}
