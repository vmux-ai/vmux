use std::collections::{HashMap, HashSet};
#[cfg(feature = "ui")]
use std::path::Path;
use std::path::PathBuf;
#[cfg(feature = "ui")]
use std::time::Instant;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::time::Deadline;
use vmux_ecs::watch::{FileWatch, FileWatchBatch, FileWatchSet, WatchCoalesce, WatchMode};
#[cfg(feature = "ui")]
use vmux_ecs::{PagePresented, PageTransition};

#[cfg(feature = "ui")]
use super::super::job::RepositoryJob;
#[cfg(feature = "ui")]
use super::super::job_runner::GitJob;
#[cfg(feature = "ui")]
use super::super::read::RepositoryRequestIdentity;
use super::super::runtime::{GitTask, Runtime};
#[cfg(feature = "ui")]
use super::super::state::{GitRepositoryLoadRevision, GitState};
#[cfg(feature = "ui")]
use super::super::status::{FileGit, GitStatusRefresh, STATUS_DEBOUNCE};
#[cfg(feature = "ui")]
use super::GitSubscriptionKind;
use super::deadline::{SubscriptionDeadline, SubscriptionRetryDeadline};
use super::info::RepoInfoCache;
use super::targets::{GitWatchKind, GitWatchRelevanceBatch, GitWatchRelevanceOutput};
use super::{GitWatch, GitWatchOwners, WatchDirty, WatchPhaseSet};

pub(super) struct WatchPipelinePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum WatchEventPhase {
    Subscriptions,
    Relevance,
}

impl Plugin for WatchPipelinePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (WatchEventPhase::Subscriptions, WatchEventPhase::Relevance)
                .chain()
                .in_set(WatchPhaseSet::Events),
        )
        .add_systems(
            Update,
            reconcile_targets
                .after(FileWatchSet::Receive)
                .before(FileWatchSet::Reconcile),
        );
        #[cfg(feature = "ui")]
        app.add_systems(
            Update,
            (
                sync_page_subscriptions.run_if(page_subscriptions_changed),
                sync_retry_deadline,
                drain,
            )
                .chain()
                .in_set(WatchEventPhase::Subscriptions),
        );
        #[cfg(not(feature = "ui"))]
        app.add_systems(
            Update,
            (sync_retry_deadline, drain)
                .chain()
                .in_set(WatchEventPhase::Subscriptions),
        );
        app.add_systems(
            Update,
            (start_relevance_tasks, poll_relevance_tasks)
                .chain()
                .in_set(WatchEventPhase::Relevance),
        );
    }
}

#[derive(Component)]
pub(super) struct TargetRegistration;

#[derive(Component, Clone)]
struct PendingGitWatchRelevance(GitWatchRelevanceBatch);

#[derive(Component)]
struct GitWatchRelevanceTask {
    fallback: GitWatchRelevanceOutput,
    task: GitTask<GitWatchRelevanceOutput>,
}

#[cfg(feature = "ui")]
struct RequestWatchRefresh {
    entity: Entity,
    refresh_catalogs: bool,
}

#[cfg(feature = "ui")]
impl Command for RequestWatchRefresh {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Some(mut state) = world.get_mut::<GitState>(self.entity) {
            let nonce = state.snapshot.nonce.wrapping_add(1).max(1);
            state.bypass_change_detection().snapshot.nonce = nonce;
            let path = state.snapshot.workspace.clone();
            if path.is_empty() {
                return;
            }
            let Some(mut revision) = world.get_mut::<GitRepositoryLoadRevision>(self.entity) else {
                return;
            };
            revision.0 = revision.0.wrapping_add(1).max(1);
            let revision = revision.0;
            world.spawn((
                GitJob::new(self.entity),
                RepositoryRequestIdentity::from(Path::new(&path)),
                RepositoryJob {
                    path: path.into(),
                    refresh_catalogs: self.refresh_catalogs,
                    revision,
                },
            ));
        } else if world.get::<FileGit>(self.entity).is_some() {
            let wake = world.get_resource::<JobWake>().map(|wake| wake.0.clone());
            let refresh = {
                let Some(mut file) = world.get_mut::<FileGit>(self.entity) else {
                    return;
                };
                GitStatusRefresh::from((
                    file.bypass_change_detection(),
                    STATUS_DEBOUNCE,
                    wake,
                    true,
                ))
            };
            if let Ok(mut entity) = world.get_entity_mut(self.entity) {
                entity.insert(refresh);
            }
        }
    }
}

#[cfg(feature = "ui")]
fn page_subscriptions_changed(
    presented: Query<(), Added<PagePresented>>,
    transitions: Query<(), Added<PageTransition>>,
    mut removed_presented: RemovedComponents<PagePresented>,
    mut removed_transitions: RemovedComponents<PageTransition>,
    mut removed_files: RemovedComponents<FileGit>,
    retry_deadlines: Query<&Deadline<SubscriptionRetryDeadline>, With<SubscriptionDeadline>>,
    mut expired_retries: RemovedComponents<Deadline<SubscriptionRetryDeadline>>,
) -> bool {
    !presented.is_empty()
        || !transitions.is_empty()
        || removed_presented.read().next().is_some()
        || removed_transitions.read().next().is_some()
        || removed_files.read().next().is_some()
        || expired_retries.read().next().is_some()
        || retry_deadlines
            .iter()
            .any(|deadline| Instant::now() >= deadline.at)
}

#[cfg(feature = "ui")]
fn sync_page_subscriptions(
    mut repo_info: Option<Single<&mut RepoInfoCache>>,
    watch: Option<NonSendMut<GitWatch>>,
    mut pages: Query<(
        Entity,
        &mut GitState,
        Option<Ref<PagePresented>>,
        Has<PageTransition>,
        &mut GitRepositoryLoadRevision,
    )>,
    files: Query<(), With<FileGit>>,
    repository_jobs: Query<&GitJob, With<RepositoryJob>>,
    mut removed_files: RemovedComponents<FileGit>,
    mut commands: Commands,
) {
    if let Some(repo_info) = repo_info.as_mut() {
        repo_info.bypass_change_detection().store.maintenance_dirty = true;
    }
    let Some(mut watch_handle) = watch else {
        return;
    };
    let mut active_pages = HashSet::new();
    for (entity, mut state, presented, transitioning, mut revision) in &mut pages {
        if transitioning {
            active_pages.insert(entity);
        }
        let Some(presented) = presented else {
            continue;
        };
        active_pages.insert(entity);
        if !presented.is_added() {
            continue;
        }
        let path = PathBuf::from(&state.snapshot.workspace);
        if path.as_os_str().is_empty()
            || WatchDirty::from((&*watch_handle, entity, path.as_path())).0
        {
            continue;
        }
        if repository_jobs.iter().any(|job| job.webview == entity) {
            continue;
        }
        watch_handle.release_subscription(entity);
        state.snapshot.nonce = state.snapshot.nonce.wrapping_add(1).max(1);
        revision.0 = revision.0.wrapping_add(1).max(1);
        commands.spawn((
            GitJob::new(entity),
            RepositoryRequestIdentity::from(path.as_path()),
            RepositoryJob {
                path,
                refresh_catalogs: true,
                revision: revision.0,
            },
        ));
    }
    for entity in removed_files.read() {
        if !files.contains(entity)
            && watch_handle
                .subscriptions
                .get(&entity)
                .is_some_and(|subscription| subscription.kind == GitSubscriptionKind::File)
        {
            watch_handle.release_subscription(entity);
        }
    }
    let inactive = watch_handle
        .subscriptions
        .iter()
        .filter_map(|(entity, subscription)| {
            (subscription.kind == GitSubscriptionKind::Page && !active_pages.contains(entity))
                .then_some(*entity)
        })
        .collect::<Vec<_>>();
    for entity in inactive {
        watch_handle.release_subscription(entity);
    }
    let retry = watch_handle
        .subscriptions
        .iter()
        .filter_map(|(entity, subscription)| {
            (!subscription.complete
                && match subscription.kind {
                    GitSubscriptionKind::Page => active_pages.contains(entity),
                    GitSubscriptionKind::File => files.contains(*entity),
                })
            .then_some(*entity)
        })
        .collect::<Vec<_>>();
    let now = Instant::now();
    for entity in retry {
        watch_handle.retry_subscription(entity, now);
    }
    watch_handle.dirty_retry_deadline = true;
}

fn sync_retry_deadline(
    If(mut watch): If<NonSendMut<GitWatch>>,
    deadlines: Query<Entity, With<SubscriptionDeadline>>,
    mut commands: Commands,
) {
    if !watch.dirty_retry_deadline {
        return;
    }
    watch.dirty_retry_deadline = false;
    let Ok(deadline_entity) = deadlines.single() else {
        return;
    };
    match Deadline::<SubscriptionRetryDeadline>::try_from(&*watch) {
        Ok(deadline) => {
            commands.entity(deadline_entity).try_insert(deadline);
        }
        Err(()) => {
            commands
                .entity(deadline_entity)
                .try_remove::<Deadline<SubscriptionRetryDeadline>>();
        }
    }
}

fn reconcile_targets(
    watch: Option<NonSendMut<GitWatch>>,
    existing: Query<(Entity, &FileWatch), With<TargetRegistration>>,
    mut commands: Commands,
) {
    let Some(mut watch) = watch else {
        for (entity, _) in &existing {
            commands.entity(entity).despawn();
        }
        return;
    };
    if !watch.dirty_watches {
        return;
    }
    watch.dirty_watches = false;
    let mut desired: HashMap<PathBuf, WatchMode> = HashMap::new();
    for target in watch.watch_references.keys() {
        let mode = if target.recursive {
            WatchMode::Recursive
        } else {
            WatchMode::NonRecursive
        };
        let entry = desired.entry(target.path.clone()).or_insert(mode);
        if mode == WatchMode::Recursive {
            *entry = WatchMode::Recursive;
        }
    }
    let mut kept = HashSet::new();
    for (entity, current) in &existing {
        let path = current.path.clone();
        match desired.get(&path).copied() {
            Some(mode) if current.mode == mode && kept.insert(path) => {}
            _ => {
                commands.entity(entity).despawn();
            }
        }
    }
    for (path, mode) in desired {
        if kept.contains(&path) {
            continue;
        }
        let file_watch = match mode {
            WatchMode::Recursive => FileWatch::recursive(path),
            WatchMode::NonRecursive => FileWatch::non_recursive(path),
        };
        commands.spawn((
            Name::new("Git watch"),
            TargetRegistration,
            file_watch,
            WatchCoalesce::new(RepoInfoCache::WATCH_DEBOUNCE)
                .with_max_latency(RepoInfoCache::WATCH_MAX_LATENCY)
                .with_max_paths(RepoInfoCache::WATCH_EVENT_LIMIT),
        ));
    }
}

fn drain(
    watch: Option<NonSendMut<GitWatch>>,
    mut batches: PopulatedMessageReader<FileWatchBatch>,
    registrations: Query<(), With<TargetRegistration>>,
    mut repo_info: Single<&mut RepoInfoCache>,
    #[cfg(feature = "ui")] active: Query<(), Or<(With<PagePresented>, With<PageTransition>)>>,
    mut commands: Commands,
) {
    let Some(watch) = watch else {
        batches.clear();
        return;
    };
    let repo_info = repo_info.bypass_change_detection();
    let mut changed = HashSet::new();
    let mut overflow = false;
    for batch in batches.read() {
        if !registrations.contains(batch.watcher) {
            continue;
        }
        overflow |= batch.overflow || batch.need_rescan;
        if overflow {
            changed.clear();
            continue;
        }
        for (path, _) in &batch.changes {
            if WatchDirty::from((&*watch, path.as_path())).0 {
                changed.insert(repo_info.store.index.canonical_path(path));
            }
        }
    }
    if changed.is_empty() && !overflow {
        return;
    }
    let owners = if overflow {
        GitWatchOwners {
            #[cfg(any(feature = "ui", test))]
            entities: watch.subscriptions.keys().copied().collect(),
            repo_info: watch.repo_info_subscriptions.keys().cloned().collect(),
        }
    } else {
        watch.matching_owners(&changed)
    };
    let mut relevance = GitWatchRelevanceBatch::default();
    #[cfg(feature = "ui")]
    for entity in owners.entities {
        if !active.contains(entity) {
            continue;
        }
        let Some(subscription) = watch.subscriptions.get(&entity) else {
            continue;
        };
        let metadata = subscription.targets.iter().any(|target| {
            target.kind == GitWatchKind::Metadata && changed.iter().any(|path| target.matches(path))
        });
        if overflow || metadata {
            let refresh_catalogs = overflow
                || subscription
                    .targets
                    .iter()
                    .any(|target| changed.iter().any(|path| target.branches_changed(path)));
            commands.queue(RequestWatchRefresh {
                entity,
                refresh_catalogs,
            });
        } else {
            relevance.add_entity(entity, &subscription.targets, &changed);
        }
    }
    for path in owners.repo_info {
        let Some(targets) = watch.repo_info_subscriptions.get(&path) else {
            continue;
        };
        let metadata = targets.iter().any(|target| {
            target.kind == GitWatchKind::Metadata
                && changed.iter().any(|changed| target.matches(changed))
        });
        if overflow || metadata {
            let branches_dirty = overflow
                || targets
                    .iter()
                    .any(|target| changed.iter().any(|path| target.branches_changed(path)));
            if let Some(entry) = repo_info.store.entries.get_mut(&path) {
                entry.dirty = true;
                entry.branches_dirty |= branches_dirty;
                if !repo_info.store.pending_tasks.contains_key(&path) {
                    repo_info.store.dirty.insert(path.clone());
                }
            }
        } else {
            relevance.add_repo_info(&path, targets, &changed);
        }
    }
    if !relevance.is_empty() {
        commands.spawn(PendingGitWatchRelevance(relevance));
    }
}

fn start_relevance_tasks(
    pending: Populated<(Entity, &PendingGitWatchRelevance), Without<GitWatchRelevanceTask>>,
    runtime: Res<Runtime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, pending) in &pending {
        let batch = pending.0.clone();
        let fallback = batch.all();
        let Ok(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || batch.read())
        else {
            break;
        };
        commands
            .entity(entity)
            .remove::<PendingGitWatchRelevance>()
            .insert(GitWatchRelevanceTask { fallback, task });
    }
}

fn poll_relevance_tasks(
    mut tasks: Populated<(Entity, &mut GitWatchRelevanceTask)>,
    If(watch): If<NonSend<GitWatch>>,
    mut repo_info: Single<&mut RepoInfoCache>,
    #[cfg(feature = "ui")] active: Query<(), Or<(With<PagePresented>, With<PageTransition>)>>,
    mut commands: Commands,
) {
    for (task_entity, mut task) in &mut tasks {
        let Some(output) = task.task.poll() else {
            continue;
        };
        commands.entity(task_entity).despawn();
        let output = output.unwrap_or_else(|_| task.fallback.clone());
        #[cfg(feature = "ui")]
        for (entity, roots) in output.entities {
            let current = active.contains(entity)
                && watch
                    .subscriptions
                    .get(&entity)
                    .is_some_and(|subscription| {
                        subscription.targets.iter().any(|target| {
                            target.kind == GitWatchKind::Worktree && roots.contains(&target.path)
                        })
                    });
            if current {
                commands.queue(RequestWatchRefresh {
                    entity,
                    refresh_catalogs: false,
                });
            }
        }
        let repo_info = repo_info.bypass_change_detection();
        for path in output.repo_info {
            if watch.repo_info_subscriptions.contains_key(&path)
                && let Some(entry) = repo_info.store.entries.get_mut(&path)
            {
                entry.dirty = true;
                if !repo_info.store.pending_tasks.contains_key(&path) {
                    repo_info.store.dirty.insert(path.clone());
                }
            }
        }
    }
}

#[cfg(all(test, feature = "ui"))]
mod tests;
