use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bevy_ecs::prelude::Entity;
use vmux_path::PathIdentity;

use super::super::worktree::RepoInfo;
use super::info::{RepoInfoCache, RepoInfoCacheEntry, RepoInfoCacheMut, RepoInfoLease};

impl RepoInfoCacheMut<'_> {
    pub(super) fn observe_with(
        &mut self,
        owner: Entity,
        path: &Path,
        active_only: bool,
    ) -> Option<RepoInfo> {
        let path = self.entry_path(path);
        let paths = HashSet::from([path.clone()]);
        let lease = RepoInfoLease { paths, active_only };
        if self.0.leases.get(&owner) != Some(&lease) {
            self.0.maintenance_dirty = true;
        }
        self.0.leases.insert(owner, lease);
        self.request(path)
    }

    pub(super) fn request(&mut self, path: PathBuf) -> Option<RepoInfo> {
        if !self.0.entries.contains_key(&path) {
            if self.0.entries.len() >= RepoInfoCache::CACHE_CAPACITY {
                let leased = self
                    .0
                    .leases
                    .values()
                    .flat_map(|lease| lease.paths.iter())
                    .collect::<HashSet<_>>();
                let expired = self
                    .0
                    .entries
                    .iter()
                    .filter(|(candidate, entry)| {
                        entry.pending.is_none() && !leased.contains(candidate)
                    })
                    .min_by_key(|(_, entry)| entry.last_accessed)
                    .map(|(candidate, _)| candidate.clone());
                if let Some(expired) = expired {
                    self.remove(&expired);
                }
            }
            if self.0.entries.len() >= RepoInfoCache::CACHE_CAPACITY {
                return None;
            }
            self.0.maintenance_dirty = true;
            self.0.dirty.insert(path.clone());
            self.0.entries.insert(
                path.clone(),
                RepoInfoCacheEntry {
                    info: None,
                    loaded: false,
                    dirty: true,
                    branches_dirty: true,
                    watch_attempted: false,
                    last_accessed: Instant::now(),
                    pending: None,
                },
            );
        }
        let entry = self.0.entries.get_mut(&path)?;
        if entry.dirty && entry.pending.is_none() {
            self.0.dirty.insert(path);
        }
        entry.last_accessed = Instant::now();
        entry.info.clone()
    }

    pub(super) fn entry_path(&mut self, path: &Path) -> PathBuf {
        let requested = path.to_path_buf();
        let path = PathIdentity::resolve(path).into_path_buf();
        if self.0.canonical.len() >= RepoInfoCache::CANONICAL_CAP
            && !self.0.canonical.contains_key(&requested)
        {
            self.0.canonical.clear();
        }
        self.0.canonical.insert(requested, path.clone());
        self.0.repositories.get(&path).cloned().unwrap_or(path)
    }

    pub(super) fn remember_repository(&mut self, path: PathBuf, info: &RepoInfo) {
        let root = info.repo_root.clone();
        let entry = self
            .0
            .repositories
            .get(&root)
            .cloned()
            .unwrap_or_else(|| path.clone());
        if entry != path {
            for lease in self.0.leases.values_mut() {
                if lease.paths.remove(&path) {
                    lease.paths.insert(entry.clone());
                    self.0.maintenance_dirty = true;
                }
            }
            self.remove(&path);
        }
        self.0.canonical.insert(path.clone(), info.identity.clone());
        self.0.repositories.insert(path, entry.clone());
        self.0
            .repositories
            .insert(info.identity.clone(), entry.clone());
        self.0.repositories.entry(root).or_insert(entry);
    }
}
