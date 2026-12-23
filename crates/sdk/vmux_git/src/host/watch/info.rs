use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use vmux_path::PathIdentity;

use super::super::runtime::GitTask;
use super::super::worktree::RepoInfo;

pub(super) struct RepoInfoCacheEntry {
    pub(super) info: Option<RepoInfo>,
    pub(super) loaded: bool,
    pub(super) dirty: bool,
    pub(super) branches_dirty: bool,
    pub(super) watch_attempted: bool,
    pub(super) last_accessed: Instant,
    pub(super) pending: Option<GitTask<Option<RepoInfo>>>,
}

#[derive(PartialEq, Eq)]
pub(super) struct RepoInfoLease {
    pub(super) paths: HashSet<PathBuf>,
    pub(super) active_only: bool,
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

    pub(super) fn remove_path(&mut self, path: &Path) {
        self.canonical.retain(|_, canonical| canonical != path);
        self.repositories.retain(|_, entry| entry != path);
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
            self.remove_path(&path);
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
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) entries: HashMap<PathBuf, RepoInfoCacheEntry>,
    pub(super) dirty: HashSet<PathBuf>,
    pub(super) pending: HashSet<PathBuf>,
    pub(super) index: RepoInfoIndex,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) leases: HashMap<Entity, RepoInfoLease>,
    pub(super) maintenance_dirty: bool,
}

impl RepoInfoStore {
    pub fn observe(&mut self, owner: Entity, path: &Path) -> Option<RepoInfo> {
        self.observe_with(owner, path, false)
    }

    pub fn observe_active(&mut self, owner: Entity, path: &Path) -> Option<RepoInfo> {
        self.observe_with(owner, path, true)
    }

    pub fn snapshot(&mut self, path: &Path) -> Option<RepoInfo> {
        let path = self.index.entry_path(path);
        self.access(path, true)
    }

    pub fn cached(&mut self, path: &Path) -> Option<RepoInfo> {
        let path = self.index.entry_path(path);
        self.access(path, false)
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
        let lease = RepoInfoLease {
            paths: observed.clone(),
            active_only: true,
        };
        if self.leases.get(&owner) != Some(&lease) {
            self.maintenance_dirty = true;
        }
        self.leases.insert(owner, lease);
        for path in observed {
            let _ = self.access(path, true);
        }
    }

    pub fn release(&mut self, owner: Entity) {
        if self.leases.remove(&owner).is_some() {
            self.maintenance_dirty = true;
        }
    }

    pub(super) fn remove(&mut self, path: &Path) {
        self.entries.remove(path);
        self.dirty.remove(path);
        self.pending.remove(path);
        self.index.remove_path(path);
    }

    fn observe_with(&mut self, owner: Entity, path: &Path, active_only: bool) -> Option<RepoInfo> {
        let path = self.index.entry_path(path);
        let lease = RepoInfoLease {
            paths: HashSet::from([path.clone()]),
            active_only,
        };
        if self.leases.get(&owner) != Some(&lease) {
            self.maintenance_dirty = true;
        }
        self.leases.insert(owner, lease);
        self.access(path, true)
    }

    fn access(&mut self, path: PathBuf, insert_missing: bool) -> Option<RepoInfo> {
        let now = Instant::now();
        if insert_missing && !self.entries.contains_key(&path) {
            if self.entries.len() >= RepoInfoCache::CACHE_CAPACITY {
                let leased: HashSet<_> =
                    self.leases.values().flat_map(|l| l.paths.iter()).collect();
                let expired = self
                    .entries
                    .iter()
                    .filter(|(c, e)| e.pending.is_none() && !leased.contains(c))
                    .min_by_key(|(_, e)| e.last_accessed)
                    .map(|(c, _)| c.clone())?;
                self.remove(&expired);
            }
            self.maintenance_dirty = true;
            self.dirty.insert(path.clone());
            self.entries.insert(
                path.clone(),
                RepoInfoCacheEntry {
                    info: None,
                    loaded: false,
                    dirty: true,
                    branches_dirty: true,
                    watch_attempted: false,
                    last_accessed: now,
                    pending: None,
                },
            );
        }
        let entry = self.entries.get_mut(&path)?;
        if insert_missing && entry.dirty && entry.pending.is_none() {
            self.dirty.insert(path);
        }
        entry.last_accessed = now;
        entry.info.clone()
    }
}

#[derive(Component)]
pub struct RepoInfoCache {
    pub store: RepoInfoStore,
    pub(super) next_gc: Instant,
    pub(super) watch_cursor: usize,
    pub(super) wake: Option<std::task::Waker>,
}

impl RepoInfoCache {
    pub(super) const IDLE_TTL: Duration = Duration::from_secs(300);
    pub(super) const WATCH_RETRY_DELAY: Duration = Duration::from_secs(1);
    pub(super) const OWNER_PATH_LIMIT: usize = 256;
    pub(super) const CACHE_CAPACITY: usize = 1024;
    pub(super) const LOAD_BUDGET: usize = 16;
    pub(super) const WATCH_EVENT_LIMIT: usize = 8192;
    pub(super) const WATCH_INPUT_CAPACITY: usize = 64;
    pub(super) const WATCH_OUTPUT_CAPACITY: usize = 1;
    pub(super) const WATCH_DEBOUNCE: Duration = Duration::from_millis(500);
    pub(super) const WATCH_MAX_LATENCY: Duration = Duration::from_secs(2);
    pub(super) const WATCH_TARGET_LIMIT: usize = 128;
    pub(super) const CANONICAL_CAP: usize = 4096;

    pub(super) fn new(wake: Option<std::task::Waker>) -> Self {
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

pub trait RepoInfoLookup {
    fn cached_main_worktree_root(&self, path: &Path) -> Option<PathBuf>;
}

impl RepoInfoLookup for RepoInfoCache {
    fn cached_main_worktree_root(&self, path: &Path) -> Option<PathBuf> {
        let mut selected = None;
        let mut length = 0;
        for entry in self.store.entries.values() {
            let Some(info) = entry.info.as_ref() else {
                continue;
            };
            if path.starts_with(&info.repo_root) && info.repo_root.as_os_str().len() > length {
                length = info.repo_root.as_os_str().len();
                selected = Some(info.main_worktree_root().to_path_buf());
            }
        }
        selected
    }
}
