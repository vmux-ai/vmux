use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;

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

#[derive(Component)]
pub struct RepoInfoCache {
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) entries: HashMap<PathBuf, RepoInfoCacheEntry>,
    pub(super) dirty: HashSet<PathBuf>,
    pub(super) pending: HashSet<PathBuf>,
    pub(super) canonical: HashMap<PathBuf, PathBuf>,
    pub(super) repositories: HashMap<PathBuf, PathBuf>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) leases: HashMap<Entity, RepoInfoLease>,
    pub(super) maintenance_dirty: bool,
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
            entries: HashMap::new(),
            dirty: HashSet::new(),
            pending: HashSet::new(),
            canonical: HashMap::new(),
            repositories: HashMap::new(),
            leases: HashMap::new(),
            maintenance_dirty: true,
            next_gc: Instant::now() + RepoInfoCache::IDLE_TTL,
            watch_cursor: 0,
            wake,
        }
    }
}

#[derive(Clone, Copy)]
pub struct RepoInfoCacheOps<'a>(pub &'a RepoInfoCache);

impl RepoInfoCacheOps<'_> {
    pub fn cached_main_worktree_root(self, path: &Path) -> Option<PathBuf> {
        let mut selected = None;
        let mut length = 0;
        for entry in self.0.entries.values() {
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

    pub(super) fn maintenance_needed(self, now: Instant) -> bool {
        self.0.maintenance_dirty || now >= self.0.next_gc
    }
}

pub struct RepoInfoCacheMut<'a>(pub &'a mut RepoInfoCache);

impl RepoInfoCacheMut<'_> {
    pub fn observe(&mut self, owner: Entity, path: &Path) -> Option<RepoInfo> {
        self.observe_with(owner, path, false)
    }

    pub fn observe_active(&mut self, owner: Entity, path: &Path) -> Option<RepoInfo> {
        self.observe_with(owner, path, true)
    }

    pub fn snapshot(&mut self, path: &Path) -> Option<RepoInfo> {
        let path = self.entry_path(path);
        self.request(path)
    }

    pub fn cached(&mut self, path: &Path) -> Option<RepoInfo> {
        let path = self.entry_path(path);
        let entry = self.0.entries.get_mut(&path)?;
        entry.last_accessed = Instant::now();
        entry.info.clone()
    }

    pub fn observe_active_paths(
        &mut self,
        owner: Entity,
        paths: impl IntoIterator<Item = PathBuf>,
    ) {
        let mut observed = HashSet::new();
        for path in paths {
            observed.insert(self.entry_path(&path));
            if observed.len() >= RepoInfoCache::OWNER_PATH_LIMIT {
                break;
            }
        }
        let lease = RepoInfoLease {
            paths: observed.clone(),
            active_only: true,
        };
        if self.0.leases.get(&owner) != Some(&lease) {
            self.0.maintenance_dirty = true;
        }
        self.0.leases.insert(owner, lease);
        for path in observed {
            let _ = self.request(path);
        }
    }

    pub fn release(&mut self, owner: Entity) {
        if self.0.leases.remove(&owner).is_some() {
            self.0.maintenance_dirty = true;
        }
    }
}
