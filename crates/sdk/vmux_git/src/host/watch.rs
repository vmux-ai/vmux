use std::collections::{HashMap, HashSet};
use std::mem;
use std::path::{Path, PathBuf};
use std::task::Waker;
use std::time::Instant;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::time::DeadlinePlugin;
use vmux_ecs::watch::{FileWatchPlugin, FileWatchSet};
use vmux_path::PathIdentity;

use super::GitUpdateSet;
use super::runtime::Runtime;
use deadline::{RepoInfoMaintenanceDeadline, SubscriptionDeadline, SubscriptionRetryDeadline};
pub use info::RepoInfoCache;
use info_maintenance::RepoInfoPlugin;
use pipeline::WatchPipelinePlugin;
#[cfg(any(feature = "ui", test))]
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
        .init_resource::<Runtime>()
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
        watch_references: HashMap::new(),
        dirty_watches: false,
        #[cfg(any(feature = "ui", test))]
        subscriptions: HashMap::new(),
        #[cfg(any(feature = "ui", test))]
        subscription_owners: HashMap::new(),
        repo_info_subscriptions: HashMap::new(),
        repo_info_owners: HashMap::new(),
        wake,
        dirty_retry_deadline: false,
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
    let watch_missing = watch.as_ref().is_some_and(|watch| watch.wake.is_none());
    let cache_missing = caches.iter().any(|cache| cache.wake.is_none());
    if !wake.is_changed() && !watch_missing && !cache_missing {
        return;
    }
    if let Some(watch) = watch.as_mut() {
        watch.wake = Some(wake.0.clone());
    }
    for mut cache in &mut caches {
        cache.wake = Some(wake.0.clone());
    }
}

struct WatchDirty(bool);

impl From<(&mut bool, &Option<Waker>)> for WatchDirty {
    fn from((dirty, wake): (&mut bool, &Option<Waker>)) -> Self {
        let changed = !mem::replace(dirty, true);
        if changed && let Some(waker) = wake {
            waker.wake_by_ref();
        }
        Self(changed)
    }
}

#[cfg(any(feature = "ui", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GitSubscriptionKind {
    Page,
    File,
}

#[cfg(any(feature = "ui", test))]
struct GitSubscription {
    kind: GitSubscriptionKind,
    path: PathBuf,
    repo_root: PathBuf,
    targets: Vec<GitWatchTarget>,
    complete: bool,
    retry_at: Instant,
}

pub(super) struct GitWatch {
    watch_references: HashMap<GitWatchTarget, usize>,
    dirty_watches: bool,
    #[cfg(any(feature = "ui", test))]
    subscriptions: HashMap<Entity, GitSubscription>,
    #[cfg(any(feature = "ui", test))]
    subscription_owners: HashMap<GitWatchTarget, HashSet<Entity>>,
    repo_info_subscriptions: HashMap<PathBuf, Vec<GitWatchTarget>>,
    repo_info_owners: HashMap<GitWatchTarget, HashSet<PathBuf>>,
    wake: Option<Waker>,
    dirty_retry_deadline: bool,
}

#[derive(Default)]
struct GitWatchOwners {
    #[cfg(any(feature = "ui", test))]
    entities: HashSet<Entity>,
    repo_info: HashSet<PathBuf>,
}

#[cfg(feature = "ui")]
struct TakenPageSubscription(Option<GitWatchSubscription>);

#[cfg(feature = "ui")]
impl From<(&mut GitWatch, Entity)> for TakenPageSubscription {
    fn from((watch, entity): (&mut GitWatch, Entity)) -> Self {
        if watch
            .subscriptions
            .get(&entity)
            .is_none_or(|subscription| subscription.kind != GitSubscriptionKind::Page)
        {
            return Self(None);
        }
        let Some(subscription) = watch.subscriptions.remove(&entity) else {
            return Self(None);
        };
        if subscription.complete {
            let _ = SubscriptionOwnerRemoval::from((
                &mut watch.subscription_owners,
                entity,
                subscription.targets.as_slice(),
            ))
            .0;
            watch.release_targets(&subscription.targets);
        } else {
            watch.dirty_retry_deadline = true;
        }
        Self(Some(GitWatchSubscription {
            repo_root: subscription.repo_root,
            targets: subscription.targets,
        }))
    }
}

#[cfg(any(feature = "ui", test))]
struct SubscriptionOwnerRemoval(usize);

#[cfg(any(feature = "ui", test))]
impl
    From<(
        &mut HashMap<GitWatchTarget, HashSet<Entity>>,
        Entity,
        &[GitWatchTarget],
    )> for SubscriptionOwnerRemoval
{
    fn from(
        (subscription_owners, entity, targets): (
            &mut HashMap<GitWatchTarget, HashSet<Entity>>,
            Entity,
            &[GitWatchTarget],
        ),
    ) -> Self {
        let mut removed = 0;
        for target in targets {
            if let Some(owners) = subscription_owners.get_mut(target) {
                if owners.remove(&entity) {
                    removed += 1;
                }
                if owners.is_empty() {
                    subscription_owners.remove(target);
                }
            }
        }
        Self(removed)
    }
}

#[cfg(any(feature = "ui", test))]
struct SubscribedRepoRoot(PathBuf);

#[cfg(any(feature = "ui", test))]
impl
    From<(
        &mut GitWatch,
        Entity,
        &Path,
        GitSubscriptionKind,
        GitWatchSubscription,
    )> for SubscribedRepoRoot
{
    fn from(
        (watch, entity, path, kind, prepared): (
            &mut GitWatch,
            Entity,
            &Path,
            GitSubscriptionKind,
            GitWatchSubscription,
        ),
    ) -> Self {
        let path = PathBuf::from(PathIdentity::lexical(path));
        if let Some(subscription) = watch.subscriptions.get_mut(&entity).filter(|subscription| {
            subscription.path == path
                && subscription.repo_root == prepared.repo_root
                && subscription.targets == prepared.targets
                && subscription.complete
        }) {
            subscription.kind = kind;
            return Self(subscription.repo_root.clone());
        }
        let (repo_root, targets) = (prepared.repo_root, prepared.targets);
        let complete = watch.acquire_targets(&targets);
        let previous = watch.subscriptions.insert(
            entity,
            GitSubscription {
                kind,
                path,
                repo_root: repo_root.clone(),
                targets: targets.clone(),
                complete,
                retry_at: Instant::now() + RepoInfoCache::WATCH_RETRY_DELAY,
            },
        );
        if let Some(previous) = previous.filter(|previous| previous.complete) {
            let _ = SubscriptionOwnerRemoval::from((
                &mut watch.subscription_owners,
                entity,
                previous.targets.as_slice(),
            ))
            .0;
            watch.release_targets(&previous.targets);
        }
        if complete {
            for target in &targets {
                watch
                    .subscription_owners
                    .entry(target.clone())
                    .or_default()
                    .insert(entity);
            }
        } else {
            watch.dirty_retry_deadline = true;
        }
        Self(repo_root)
    }
}

impl GitWatch {
    #[cfg(feature = "ui")]
    fn has_page_subscription(&self, entity: Entity, path: &Path) -> bool {
        let path = PathIdentity::lexical(path);
        self.subscriptions.get(&entity).is_some_and(|subscription| {
            subscription.kind == GitSubscriptionKind::Page
                && subscription.complete
                && PathIdentity::lexical(&subscription.path) == path
        })
    }

    fn matches_watched_path(&self, path: &Path) -> bool {
        !path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(".lock"))
            && self
                .watch_references
                .keys()
                .any(|target| target.matches(path))
    }

    #[cfg(any(feature = "ui", test))]
    pub(super) fn subscribe_file(
        &mut self,
        entity: Entity,
        path: &Path,
        prepared: GitWatchSubscription,
    ) -> Result<PathBuf, super::repository::GitError> {
        Ok(SubscribedRepoRoot::from((self, entity, path, GitSubscriptionKind::File, prepared)).0)
    }

    #[cfg(any(feature = "ui", test))]
    pub(super) fn subscribe_page(
        &mut self,
        entity: Entity,
        path: &Path,
        prepared: GitWatchSubscription,
    ) -> Result<PathBuf, super::repository::GitError> {
        Ok(SubscribedRepoRoot::from((self, entity, path, GitSubscriptionKind::Page, prepared)).0)
    }

    #[cfg(feature = "ui")]
    pub(super) fn take_page_subscription(
        &mut self,
        entity: Entity,
    ) -> Option<GitWatchSubscription> {
        TakenPageSubscription::from((self, entity)).0
    }

    #[cfg(test)]
    fn subscribe_file_now(
        &mut self,
        entity: Entity,
        path: &Path,
    ) -> Result<PathBuf, super::repository::GitError> {
        let repository = super::repository::Repository::discover(path)?;
        let prepared = GitWatchSubscription::read(&repository.0)?;
        self.subscribe_file(entity, path, prepared)
    }

    #[cfg(any(feature = "ui", test))]
    pub(super) fn release_subscription(&mut self, entity: Entity) {
        let Some(subscription) = self.subscriptions.remove(&entity) else {
            return;
        };
        if subscription.complete {
            let _ = SubscriptionOwnerRemoval::from((
                &mut self.subscription_owners,
                entity,
                subscription.targets.as_slice(),
            ))
            .0;
            self.release_targets(&subscription.targets);
        } else {
            self.dirty_retry_deadline = true;
        }
    }

    fn next_retry_at(&self) -> Option<Instant> {
        #[cfg(any(feature = "ui", test))]
        {
            self.subscriptions
                .values()
                .filter(|subscription| !subscription.complete)
                .map(|subscription| subscription.retry_at)
                .min()
        }
        #[cfg(not(any(feature = "ui", test)))]
        {
            None
        }
    }

    #[cfg(any(feature = "ui", test))]
    fn retry_subscription(&mut self, entity: Entity, now: Instant) {
        let Some(subscription) = self.subscriptions.get(&entity) else {
            return;
        };
        if subscription.complete || now < subscription.retry_at {
            return;
        }
        let targets = subscription.targets.clone();
        let complete = self.acquire_targets(&targets);
        let Some(subscription) = self.subscriptions.get_mut(&entity) else {
            if complete {
                self.release_targets(&targets);
            }
            return;
        };
        subscription.complete = complete;
        subscription.retry_at = now + RepoInfoCache::WATCH_RETRY_DELAY;
        if complete {
            for target in &targets {
                self.subscription_owners
                    .entry(target.clone())
                    .or_default()
                    .insert(entity);
            }
        }
        self.dirty_retry_deadline = true;
    }

    fn acquire_targets(&mut self, targets: &[GitWatchTarget]) -> bool {
        let missing = targets
            .iter()
            .filter(|target| !self.watch_references.contains_key(*target))
            .count();
        if self.watch_references.len().saturating_add(missing) > RepoInfoCache::WATCH_TARGET_LIMIT {
            tracing::warn!(
                current = self.watch_references.len(),
                requested = missing,
                limit = RepoInfoCache::WATCH_TARGET_LIMIT,
                "git watch target limit reached"
            );
            return false;
        }
        for target in targets {
            if let Some(references) = self.watch_references.get_mut(target) {
                *references += 1;
                continue;
            }
            self.watch_references.insert(target.clone(), 1);
            let _ = WatchDirty::from((&mut self.dirty_watches, &self.wake)).0;
        }
        true
    }

    fn release_targets(&mut self, targets: &[GitWatchTarget]) {
        for target in targets {
            if let Some(references) = self.watch_references.get_mut(target) {
                if *references > 1 {
                    *references -= 1;
                } else {
                    self.watch_references.remove(target);
                    let _ = WatchDirty::from((&mut self.dirty_watches, &self.wake)).0;
                }
            }
        }
    }

    fn remove_repo_info_owner(&mut self, path: &Path, targets: &[GitWatchTarget]) {
        for target in targets {
            if let Some(owners) = self.repo_info_owners.get_mut(target) {
                owners.remove(path);
                if owners.is_empty() {
                    self.repo_info_owners.remove(target);
                }
            }
        }
    }

    fn matching_owners(&self, changed: &HashSet<PathBuf>) -> GitWatchOwners {
        let mut owners = GitWatchOwners::default();
        #[cfg(any(feature = "ui", test))]
        for (target, entities) in &self.subscription_owners {
            if changed.iter().any(|path| target.matches(path)) {
                owners.entities.extend(entities);
            }
        }
        for (target, paths) in &self.repo_info_owners {
            if changed.iter().any(|path| target.matches(path)) {
                owners.repo_info.extend(paths.iter().cloned());
            }
        }
        owners
    }

    fn release_inactive_repo_info(
        &mut self,
        repo_info: &mut RepoInfoCache,
        active: &HashSet<PathBuf>,
    ) {
        let keys = self.repo_info_subscriptions.keys();
        let paths: Vec<_> = keys.filter(|p| !active.contains(*p)).cloned().collect();
        for path in paths {
            if let Some(targets) = self.repo_info_subscriptions.remove(&path) {
                self.remove_repo_info_owner(&path, &targets);
                self.release_targets(&targets);
            }
            if let Some(entry) = repo_info.store.entries.get_mut(&path) {
                entry.watch_attempted = false;
            }
        }
    }

    fn subscribe_repo_info(
        &mut self,
        path: &Path,
        info: Option<&super::worktree::RepoInfo>,
    ) -> bool {
        let path = PathBuf::from(PathIdentity::lexical(path));
        let targets = GitWatchTarget::for_repo_info(&path, info);
        if self.repo_info_subscriptions.get(&path) == Some(&targets) {
            return true;
        }
        if !self.acquire_targets(&targets) {
            return false;
        }
        if let Some(previous) = self
            .repo_info_subscriptions
            .insert(path.clone(), targets.clone())
        {
            self.remove_repo_info_owner(&path, &previous);
            self.release_targets(&previous);
        }
        for target in &targets {
            self.repo_info_owners
                .entry(target.clone())
                .or_default()
                .insert(path.clone());
        }
        true
    }

    #[cfg(test)]
    pub(super) fn test() -> Self {
        Self {
            watch_references: HashMap::new(),
            dirty_watches: false,
            #[cfg(any(feature = "ui", test))]
            subscriptions: HashMap::new(),
            #[cfg(any(feature = "ui", test))]
            subscription_owners: HashMap::new(),
            repo_info_subscriptions: HashMap::new(),
            repo_info_owners: HashMap::new(),
            wake: None,
            dirty_retry_deadline: false,
        }
    }

    #[cfg(all(test, feature = "ui"))]
    pub(super) fn has_subscription(&self, entity: Entity) -> bool {
        self.subscriptions.contains_key(&entity)
    }
}

#[cfg(test)]
mod tests;
