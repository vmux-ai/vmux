use std::collections::{HashMap, HashSet};
use std::mem;
use std::path::{Path, PathBuf};
use std::task::Waker;
#[cfg(any(feature = "ui", test))]
use std::time::Instant;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::time::{Deadline, DeadlinePlugin};
use vmux_ecs::watch::{FileWatchPlugin, FileWatchSet};
use vmux_path::{LexicalPath, PathIdentity};

use super::GitUpdateSet;
use super::runtime::Runtime;
use super::worktree::RepoInfo;
use deadline::{RepoInfoMaintenanceDeadline, SubscriptionDeadline, SubscriptionRetryDeadline};
pub use info::{
    RepoInfoCache, RepoInfoCached, RepoInfoLeaseReleased, RepoInfoPathsObserved, RepoInfoSnapshot,
};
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
    commands.spawn((
        Name::new("Repository info cache"),
        RepoInfoCache::from(wake),
    ));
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

pub(super) struct WatchDirty(pub(super) bool);

impl From<(&mut bool, &Option<Waker>)> for WatchDirty {
    fn from((dirty, wake): (&mut bool, &Option<Waker>)) -> Self {
        let changed = !mem::replace(dirty, true);
        if changed && let Some(waker) = wake {
            waker.wake_by_ref();
        }
        Self(changed)
    }
}

#[cfg(feature = "ui")]
impl From<(&GitWatch, Entity, &Path)> for WatchDirty {
    fn from((watch, entity, path): (&GitWatch, Entity, &Path)) -> Self {
        let lexical = PathIdentity::from(LexicalPath(path));
        Self(watch.subscriptions.get(&entity).is_some_and(|sub| {
            sub.kind == GitSubscriptionKind::Page
                && sub.complete
                && PathIdentity::from(LexicalPath(sub.path.as_ref())) == lexical
        }))
    }
}

impl From<(&GitWatch, &Path)> for WatchDirty {
    fn from((watch, path): (&GitWatch, &Path)) -> Self {
        Self(
            !path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".lock"))
                && watch
                    .watch_references
                    .keys()
                    .any(|target| Self::from((target, path)).0),
        )
    }
}

impl TryFrom<&GitWatch> for Deadline<SubscriptionRetryDeadline> {
    type Error = ();

    fn try_from(watch: &GitWatch) -> Result<Self, Self::Error> {
        #[cfg(any(feature = "ui", test))]
        {
            watch
                .subscriptions
                .values()
                .filter(|sub| !sub.complete)
                .map(|sub| sub.retry_at)
                .min()
                .map(Self::from)
                .ok_or(())
        }
        #[cfg(not(any(feature = "ui", test)))]
        {
            let _ = watch;
            Err(())
        }
    }
}

#[cfg(any(feature = "ui", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::host) enum GitSubscriptionKind {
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

#[cfg(feature = "ui")]
pub(in crate::host) struct TakenPageSubscription(pub(in crate::host) Option<GitWatchSubscription>);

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
            let _ = WatchDirty::from((&mut *watch, subscription.targets.as_slice(), None));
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
pub(in crate::host) struct SubscribedRepoRoot;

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
        let path = PathBuf::from(PathIdentity::from(LexicalPath(path)));
        if let Some(subscription) = watch.subscriptions.get_mut(&entity).filter(|subscription| {
            subscription.path == path
                && subscription.repo_root == prepared.repo_root
                && subscription.targets == prepared.targets
                && subscription.complete
        }) {
            subscription.kind = kind;
            return Self;
        }
        let (repo_root, targets) = (prepared.repo_root, prepared.targets);
        let complete = WatchDirty::from((&mut *watch, targets.as_slice())).0;
        let previous = watch.subscriptions.insert(
            entity,
            GitSubscription {
                kind,
                path,
                repo_root,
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
            let _ = WatchDirty::from((&mut *watch, previous.targets.as_slice(), None));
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
        Self
    }
}

#[cfg(any(feature = "ui", test))]
impl From<(&mut GitWatch, Entity)> for WatchDirty {
    fn from((watch, entity): (&mut GitWatch, Entity)) -> Self {
        let Some(subscription) = watch.subscriptions.remove(&entity) else {
            return Self(false);
        };
        if subscription.complete {
            let _ = SubscriptionOwnerRemoval::from((
                &mut watch.subscription_owners,
                entity,
                subscription.targets.as_slice(),
            ))
            .0;
            let _ = Self::from((watch, subscription.targets.as_slice(), None));
        } else {
            watch.dirty_retry_deadline = true;
        }
        Self(true)
    }
}

#[cfg(any(feature = "ui", test))]
impl From<(&mut GitWatch, Entity, Instant)> for WatchDirty {
    fn from((watch, entity, now): (&mut GitWatch, Entity, Instant)) -> Self {
        let Some(subscription) = watch.subscriptions.get(&entity) else {
            return Self(false);
        };
        if subscription.complete || now < subscription.retry_at {
            return Self(false);
        }
        let targets = subscription.targets.clone();
        let complete = Self::from((&mut *watch, targets.as_slice())).0;
        let Some(subscription) = watch.subscriptions.get_mut(&entity) else {
            if complete {
                let _ = Self::from((watch, targets.as_slice(), None));
            }
            return Self(false);
        };
        subscription.complete = complete;
        subscription.retry_at = now + RepoInfoCache::WATCH_RETRY_DELAY;
        if complete {
            for target in &targets {
                watch
                    .subscription_owners
                    .entry(target.clone())
                    .or_default()
                    .insert(entity);
            }
        }
        watch.dirty_retry_deadline = true;
        Self(complete)
    }
}

impl From<(&mut GitWatch, &[GitWatchTarget])> for WatchDirty {
    fn from((watch, targets): (&mut GitWatch, &[GitWatchTarget])) -> Self {
        let missing = targets
            .iter()
            .filter(|target| !watch.watch_references.contains_key(*target))
            .count();
        if watch.watch_references.len().saturating_add(missing) > RepoInfoCache::WATCH_TARGET_LIMIT
        {
            tracing::warn!(
                current = watch.watch_references.len(),
                requested = missing,
                limit = RepoInfoCache::WATCH_TARGET_LIMIT,
                "git watch target limit reached"
            );
            return Self(false);
        }
        for target in targets {
            if let Some(references) = watch.watch_references.get_mut(target) {
                *references += 1;
                continue;
            }
            watch.watch_references.insert(target.clone(), 1);
            let _ = Self::from((&mut watch.dirty_watches, &watch.wake)).0;
        }
        Self(true)
    }
}

impl From<(&mut GitWatch, &[GitWatchTarget], Option<&Path>)> for WatchDirty {
    fn from((watch, targets, owner): (&mut GitWatch, &[GitWatchTarget], Option<&Path>)) -> Self {
        if let Some(path) = owner {
            for target in targets {
                if let Some(owners) = watch.repo_info_owners.get_mut(target) {
                    owners.remove(path);
                    if owners.is_empty() {
                        watch.repo_info_owners.remove(target);
                    }
                }
            }
        }
        for target in targets {
            if let Some(references) = watch.watch_references.get_mut(target) {
                if *references > 1 {
                    *references -= 1;
                } else {
                    watch.watch_references.remove(target);
                    let _ = Self::from((&mut watch.dirty_watches, &watch.wake)).0;
                }
            }
        }
        Self(true)
    }
}

impl From<(&mut GitWatch, &mut RepoInfoCache, &HashSet<PathBuf>)> for WatchDirty {
    fn from(
        (watch, repo_info, active): (&mut GitWatch, &mut RepoInfoCache, &HashSet<PathBuf>),
    ) -> Self {
        let keys = watch.repo_info_subscriptions.keys();
        let paths: Vec<_> = keys.filter(|p| !active.contains(*p)).cloned().collect();
        for path in paths {
            if let Some(targets) = watch.repo_info_subscriptions.remove(&path) {
                let _ = Self::from((&mut *watch, targets.as_slice(), Some(path.as_path())));
            }
            if let Some(entry) = repo_info.store.entries.get_mut(&path) {
                entry.watch_attempted = false;
            }
        }
        Self(true)
    }
}

impl From<(&mut GitWatch, &Path, Option<&RepoInfo>)> for WatchDirty {
    fn from((watch, path, info): (&mut GitWatch, &Path, Option<&RepoInfo>)) -> Self {
        let path = PathBuf::from(PathIdentity::from(LexicalPath(path)));
        let targets = GitWatchSubscription::from((path.as_path(), info)).targets;
        if watch.repo_info_subscriptions.get(&path) == Some(&targets) {
            return Self(true);
        }
        if !Self::from((&mut *watch, targets.as_slice())).0 {
            return Self(false);
        }
        if let Some(previous) = watch
            .repo_info_subscriptions
            .insert(path.clone(), targets.clone())
        {
            let _ = Self::from((&mut *watch, previous.as_slice(), Some(path.as_path())));
        }
        for target in &targets {
            watch
                .repo_info_owners
                .entry(target.clone())
                .or_default()
                .insert(path.clone());
        }
        Self(true)
    }
}

#[cfg(test)]
impl GitWatch {
    fn subscribe_file_now(
        &mut self,
        entity: Entity,
        path: &Path,
    ) -> Result<(), super::repository::GitError> {
        let repository = super::repository::Repository::try_from(path)?;
        let prepared = GitWatchSubscription::try_from(repository.0.as_path())?;
        let _ = SubscribedRepoRoot::from((self, entity, path, GitSubscriptionKind::File, prepared));
        Ok(())
    }

    pub(super) fn test() -> Self {
        Self {
            watch_references: HashMap::new(),
            dirty_watches: false,
            subscriptions: HashMap::new(),
            subscription_owners: HashMap::new(),
            repo_info_subscriptions: HashMap::new(),
            repo_info_owners: HashMap::new(),
            wake: None,
            dirty_retry_deadline: false,
        }
    }

    #[cfg(feature = "ui")]
    pub(super) fn has_subscription(&self, entity: Entity) -> bool {
        self.subscriptions.contains_key(&entity)
    }
}

#[cfg(test)]
mod tests;
