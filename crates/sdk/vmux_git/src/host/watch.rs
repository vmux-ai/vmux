use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::task::Waker;
use std::time::Instant;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::time::DeadlinePlugin;
use vmux_ecs::watch::{FileWatchPlugin, FileWatchSet};
use vmux_path::PathIdentity;

use super::GitUpdateSet;
use super::runtime::GitRuntime;
use deadline::{RepoInfoMaintenanceDeadline, SubscriptionDeadline, SubscriptionRetryDeadline};
pub use info::RepoInfoCache;
use info_maintenance::RepoInfoPlugin;
use pipeline::WatchPipelinePlugin;
pub(crate) use targets::GitWatchSubscription;
use targets::GitWatchTarget;

mod deadline;
mod info;
mod info_maintenance;
mod pipeline;
mod targets;

#[vmux_ecs::system_set]
enum WatchPhaseSet {
    Events,
    RepoInfo,
}

pub(super) struct WatchPlugin;

impl Plugin for WatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FileWatchPlugin,
            DeadlinePlugin::<SubscriptionRetryDeadline>::default(),
            DeadlinePlugin::<RepoInfoMaintenanceDeadline>::default(),
        ))
        .init_resource::<GitRuntime>()
        .add_systems(Startup, (initialize, spawn_repo_info_cache))
        .add_systems(Update, sync_wake.before(WatchPhaseSet::Events))
        .configure_sets(
            Update,
            (WatchPhaseSet::Events, WatchPhaseSet::RepoInfo)
                .chain()
                .after(FileWatchSet::Receive)
                .in_set(GitUpdateSet::Watch),
        )
        .add_plugins((WatchPipelinePlugin, RepoInfoPlugin));
    }
}

fn initialize(world: &mut World) {
    if world.contains_non_send::<GitWatch>() {
        return;
    }
    let wake = world
        .get_resource::<vmux_ecs::JobWake>()
        .map(|wrapper| wrapper.0.clone());
    world.spawn((
        Name::new("Git watch subscription deadline"),
        SubscriptionDeadline,
    ));
    world.insert_non_send(GitWatch {
        targets: WatchTargets {
            references: HashMap::new(),
            dirty: false,
            wake,
        },
        entities: EntityWatchSubscriptions::default(),
        repo_info: RepoInfoWatches::default(),
    });
}

fn spawn_repo_info_cache(proxy: Option<Res<vmux_ecs::JobWake>>, mut commands: Commands) {
    let wake = proxy.map(|wrapper| wrapper.0.clone());
    commands.spawn((Name::new("Repository info cache"), RepoInfoCache::new(wake)));
}

fn sync_wake(
    If(wake): If<Res<vmux_ecs::JobWake>>,
    mut watch: Option<NonSendMut<GitWatch>>,
    mut caches: Query<&mut RepoInfoCache>,
) {
    let watch_missing = watch
        .as_ref()
        .is_some_and(|watch| watch.targets.wake.is_none());
    let cache_missing = caches.iter().any(|cache| cache.wake.is_none());
    if !wake.is_changed() && !watch_missing && !cache_missing {
        return;
    }
    if let Some(watch) = watch.as_mut() {
        watch.targets.wake = Some(wake.0.clone());
    }
    for mut cache in &mut caches {
        cache.wake = Some(wake.0.clone());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GitSubscriptionKind {
    Page,
    File,
}

struct GitSubscription {
    kind: GitSubscriptionKind,
    path: PathBuf,
    repo_root: PathBuf,
    targets: Vec<GitWatchTarget>,
    complete: bool,
    retry_at: Instant,
}

#[derive(Default)]
struct WatchTargets {
    references: HashMap<GitWatchTarget, usize>,
    dirty: bool,
    wake: Option<Waker>,
}

impl WatchTargets {
    fn mark_dirty(&mut self) {
        if !std::mem::replace(&mut self.dirty, true)
            && let Some(waker) = &self.wake
        {
            waker.wake_by_ref();
        }
    }

    fn matches_path(&self, path: &Path) -> bool {
        !GitWatchTarget::is_lock_path(path)
            && self.references.keys().any(|target| target.matches(path))
    }

    fn acquire(&mut self, targets: &[GitWatchTarget]) -> bool {
        let missing = targets
            .iter()
            .filter(|target| !self.references.contains_key(*target))
            .count();
        if self.references.len().saturating_add(missing) > RepoInfoCache::WATCH_TARGET_LIMIT {
            tracing::warn!(
                current = self.references.len(),
                requested = missing,
                limit = RepoInfoCache::WATCH_TARGET_LIMIT,
                "git watch target limit reached"
            );
            return false;
        }
        for target in targets {
            if let Some(references) = self.references.get_mut(target) {
                *references += 1;
                continue;
            }
            self.references.insert(target.clone(), 1);
            self.mark_dirty();
        }
        true
    }

    fn release(&mut self, targets: &[GitWatchTarget]) {
        for target in targets {
            if let Some(references) = self.references.get_mut(target) {
                if *references > 1 {
                    *references -= 1;
                } else {
                    self.references.remove(target);
                    self.mark_dirty();
                }
            }
        }
    }
}

#[derive(Default)]
struct EntityWatchOwners(HashMap<GitWatchTarget, HashSet<Entity>>);

impl EntityWatchOwners {
    fn add(&mut self, entity: Entity, targets: &[GitWatchTarget]) {
        for target in targets {
            self.0.entry(target.clone()).or_default().insert(entity);
        }
    }

    fn remove(&mut self, entity: Entity, targets: &[GitWatchTarget]) {
        for target in targets {
            if let Some(owners) = self.0.get_mut(target) {
                owners.remove(&entity);
                if owners.is_empty() {
                    self.0.remove(target);
                }
            }
        }
    }

    fn collect_matching(&self, changed: &HashSet<PathBuf>, out: &mut HashSet<Entity>) {
        for (target, entities) in &self.0 {
            if changed.iter().any(|path| target.matches(path)) {
                out.extend(entities);
            }
        }
    }
}

#[derive(Default)]
struct EntityWatchSubscriptions {
    entries: HashMap<Entity, GitSubscription>,
    owners: EntityWatchOwners,
    dirty_retry_deadline: bool,
}

impl EntityWatchSubscriptions {
    fn has_page(&self, entity: Entity, path: &Path) -> bool {
        let path = PathIdentity::lexical(path);
        self.entries.get(&entity).is_some_and(|subscription| {
            subscription.kind == GitSubscriptionKind::Page
                && subscription.complete
                && PathIdentity::lexical(&subscription.path) == path
        })
    }

    fn subscribe(
        &mut self,
        targets: &mut WatchTargets,
        entity: Entity,
        path: &Path,
        kind: GitSubscriptionKind,
        prepared: GitWatchSubscription,
    ) -> Result<PathBuf, super::repository::GitError> {
        let path = PathBuf::from(PathIdentity::lexical(path));
        if let Some(subscription) = self.entries.get_mut(&entity).filter(|subscription| {
            subscription.path == path
                && subscription.repo_root == prepared.repo_root
                && subscription.targets == prepared.targets
                && subscription.complete
        }) {
            subscription.kind = kind;
            return Ok(subscription.repo_root.clone());
        }
        let (repo_root, watch_targets) = (prepared.repo_root, prepared.targets);
        let complete = targets.acquire(&watch_targets);
        let previous = self.entries.insert(
            entity,
            GitSubscription {
                kind,
                path,
                repo_root: repo_root.clone(),
                targets: watch_targets.clone(),
                complete,
                retry_at: Instant::now() + RepoInfoCache::WATCH_RETRY_DELAY,
            },
        );
        if let Some(previous) = previous.filter(|previous| previous.complete) {
            self.owners.remove(entity, &previous.targets);
            targets.release(&previous.targets);
        }
        if complete {
            self.owners.add(entity, &watch_targets);
        } else {
            self.dirty_retry_deadline = true;
        }
        Ok(repo_root)
    }

    fn take_page(
        &mut self,
        targets: &mut WatchTargets,
        entity: Entity,
    ) -> Option<GitWatchSubscription> {
        if self
            .entries
            .get(&entity)
            .is_none_or(|subscription| subscription.kind != GitSubscriptionKind::Page)
        {
            return None;
        }
        let subscription = self.entries.remove(&entity)?;
        if subscription.complete {
            self.owners.remove(entity, &subscription.targets);
            targets.release(&subscription.targets);
        } else {
            self.dirty_retry_deadline = true;
        }
        Some(GitWatchSubscription {
            repo_root: subscription.repo_root,
            targets: subscription.targets,
        })
    }

    fn release(&mut self, targets: &mut WatchTargets, entity: Entity) {
        let Some(subscription) = self.entries.remove(&entity) else {
            return;
        };
        if subscription.complete {
            self.owners.remove(entity, &subscription.targets);
            targets.release(&subscription.targets);
        } else {
            self.dirty_retry_deadline = true;
        }
    }

    fn next_retry_at(&self) -> Option<Instant> {
        self.entries
            .values()
            .filter(|subscription| !subscription.complete)
            .map(|subscription| subscription.retry_at)
            .min()
    }
}

#[derive(Default)]
struct RepoInfoWatches {
    subscriptions: HashMap<PathBuf, Vec<GitWatchTarget>>,
    owners: HashMap<GitWatchTarget, HashSet<PathBuf>>,
}

impl RepoInfoWatches {
    fn add_owner(&mut self, path: &Path, targets: &[GitWatchTarget]) {
        for target in targets {
            self.owners
                .entry(target.clone())
                .or_default()
                .insert(path.to_path_buf());
        }
    }

    fn remove_owner(&mut self, path: &Path, targets: &[GitWatchTarget]) {
        for target in targets {
            if let Some(owners) = self.owners.get_mut(target) {
                owners.remove(path);
                if owners.is_empty() {
                    self.owners.remove(target);
                }
            }
        }
    }

    fn remove_path(&mut self, targets: &mut WatchTargets, path: &Path) {
        if let Some(watch_targets) = self.subscriptions.remove(path) {
            self.remove_owner(path, &watch_targets);
            targets.release(&watch_targets);
        }
    }

    fn collect_matching(&self, changed: &HashSet<PathBuf>, out: &mut HashSet<PathBuf>) {
        for (target, paths) in &self.owners {
            if changed.iter().any(|path| target.matches(path)) {
                out.extend(paths.iter().cloned());
            }
        }
    }

    fn release_inactive(
        &mut self,
        targets: &mut WatchTargets,
        repo_info: &mut RepoInfoCache,
        active: &HashSet<PathBuf>,
    ) {
        let paths: Vec<_> = self
            .subscriptions
            .keys()
            .filter(|path| !active.contains(*path))
            .cloned()
            .collect();
        for path in paths {
            self.remove_path(targets, &path);
            if let Some(entry) = repo_info.store.entries.get_mut(&path) {
                entry.watch_attempted = false;
            }
        }
    }

    fn subscribe(
        &mut self,
        targets: &mut WatchTargets,
        path: &Path,
        info: Option<&super::worktree::RepoInfo>,
    ) -> bool {
        let path = PathBuf::from(PathIdentity::lexical(path));
        let watch_targets = GitWatchTarget::for_repo_info(&path, info);
        if self.subscriptions.get(&path) == Some(&watch_targets) {
            return true;
        }
        if !targets.acquire(&watch_targets) {
            return false;
        }
        if let Some(previous) = self
            .subscriptions
            .insert(path.clone(), watch_targets.clone())
        {
            self.remove_owner(&path, &previous);
            targets.release(&previous);
        }
        self.add_owner(&path, &watch_targets);
        true
    }
}

pub(super) struct GitWatch {
    targets: WatchTargets,
    entities: EntityWatchSubscriptions,
    repo_info: RepoInfoWatches,
}

#[derive(Default)]
struct GitWatchOwners {
    entities: HashSet<Entity>,
    repo_info: HashSet<PathBuf>,
}

impl GitWatch {
    pub(super) fn subscribe_file(
        &mut self,
        entity: Entity,
        path: &Path,
        prepared: GitWatchSubscription,
    ) -> Result<PathBuf, super::repository::GitError> {
        self.entities.subscribe(
            &mut self.targets,
            entity,
            path,
            GitSubscriptionKind::File,
            prepared,
        )
    }

    pub(super) fn subscribe_page(
        &mut self,
        entity: Entity,
        path: &Path,
        prepared: GitWatchSubscription,
    ) -> Result<PathBuf, super::repository::GitError> {
        self.entities.subscribe(
            &mut self.targets,
            entity,
            path,
            GitSubscriptionKind::Page,
            prepared,
        )
    }

    pub(super) fn take_page_subscription(
        &mut self,
        entity: Entity,
    ) -> Option<GitWatchSubscription> {
        self.entities.take_page(&mut self.targets, entity)
    }

    pub(super) fn release_subscription(&mut self, entity: Entity) {
        self.entities.release(&mut self.targets, entity);
    }

    pub(super) fn retry_subscription(&mut self, entity: Entity, now: Instant) {
        let Some(subscription) = self.entities.entries.get(&entity) else {
            return;
        };
        if subscription.complete || now < subscription.retry_at {
            return;
        }
        let watch_targets = subscription.targets.clone();
        let complete = self.targets.acquire(&watch_targets);
        let Some(subscription) = self.entities.entries.get_mut(&entity) else {
            if complete {
                self.targets.release(&watch_targets);
            }
            return;
        };
        subscription.complete = complete;
        subscription.retry_at = now + RepoInfoCache::WATCH_RETRY_DELAY;
        if complete {
            self.entities.owners.add(entity, &watch_targets);
        }
        self.entities.dirty_retry_deadline = true;
    }

    fn matching_owners(&self, changed: &HashSet<PathBuf>) -> GitWatchOwners {
        let mut owners = GitWatchOwners::default();
        self.entities
            .owners
            .collect_matching(changed, &mut owners.entities);
        self.repo_info
            .collect_matching(changed, &mut owners.repo_info);
        owners
    }

    #[cfg(test)]
    fn subscribe_file_now(
        &mut self,
        entity: Entity,
        path: &Path,
    ) -> Result<PathBuf, super::repository::GitError> {
        let repository = super::repository::GitRepository::discover(path)?;
        let prepared = GitWatchSubscription::read(&repository.0)?;
        self.subscribe_file(entity, path, prepared)
    }

    #[cfg(test)]
    pub(super) fn test() -> Self {
        Self {
            targets: WatchTargets::default(),
            entities: EntityWatchSubscriptions::default(),
            repo_info: RepoInfoWatches::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn has_subscription(&self, entity: Entity) -> bool {
        self.entities.entries.contains_key(&entity)
    }

    #[cfg(test)]
    fn subscribe_repo_info_test(
        &mut self,
        path: &Path,
        info: Option<&super::worktree::RepoInfo>,
    ) -> bool {
        self.repo_info.subscribe(&mut self.targets, path, info)
    }
}

#[cfg(test)]
mod tests;
