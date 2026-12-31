use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::task::Waker;
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_path::PathIdentity;

use crate::core::repository::CatalogPage;
use crate::event::{FileStatus, GitFileStatus};

use super::super::diff::FileDiffRefresh;
use super::super::repository::{Repository, RepositoryQuery};
use super::super::runtime::{GitTask, Runtime};
use super::super::watch::{
    GitSubscriptionKind, GitWatch, GitWatchSubscription, SubscribedRepoRoot,
};
use super::debounce::{GitStatusScheduler, ScheduledGitStatusWake};
use super::{FileGit, FileGitStatusApplied, STATUS_DEBOUNCE, StatusSet};
use crate::DiffSource;

pub(super) struct StatusSchedulerPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StatusRefreshPhase {
    Schedule,
    Poll,
    Collect,
}

impl Plugin for StatusSchedulerPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(file_added)
            .add_observer(start_refreshes)
            .configure_sets(
                Update,
                (
                    StatusRefreshPhase::Schedule,
                    StatusRefreshPhase::Poll,
                    StatusRefreshPhase::Collect,
                )
                    .chain()
                    .in_set(StatusSet::Refresh),
            )
            .add_systems(
                Update,
                refresh_changed_sources.in_set(StatusRefreshPhase::Schedule),
            )
            .add_systems(
                Update,
                (poll_refreshes, cancel_stale_tasks)
                    .chain()
                    .in_set(StatusRefreshPhase::Poll),
            )
            .add_systems(Update, poll_tasks.in_set(StatusRefreshPhase::Collect))
            .add_systems(Update, submit_requests.in_set(StatusSet::Dispatch));
        if app
            .world_mut()
            .query_filtered::<Entity, With<GitStatusScheduler>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Git status scheduler"),
                GitStatusScheduler::default(),
            ));
        }
    }
}

#[derive(Component)]
#[component(immutable)]
pub(in crate::host) struct GitStatusRefresh {
    pub(super) revision: u64,
    pub(super) due: Instant,
    pub(super) wake: Option<Waker>,
    pub(super) discover_repository: bool,
}

#[derive(Component, Clone, Debug)]
struct PendingGitStatus {
    repo_root: Option<PathBuf>,
    path: PathBuf,
    document: u64,
    revision: u64,
    dirty: bool,
    prepare_watch: bool,
}

struct GitStatusRequestInput {
    webview: Entity,
    path: PathBuf,
    document: u64,
    revision: u64,
    dirty: bool,
    repo_root: Option<PathBuf>,
    prepare_watch: bool,
}

impl From<&GitStatusRequestInput> for GitStatusRequestIdentity {
    fn from(input: &GitStatusRequestInput) -> Self {
        Self {
            webview: input.webview,
            document: input.document,
            revision: input.revision,
        }
    }
}

#[derive(Component)]
struct GitStatusTask {
    key: Option<PathBuf>,
    requests: Vec<GitStatusRequestIdentity>,
    task: GitTask<GitStatusResults>,
}

#[derive(Clone, Copy)]
struct GitStatusRequestIdentity {
    webview: Entity,
    document: u64,
    revision: u64,
}

struct GitStatusResult {
    identity: GitStatusRequestIdentity,
    status: Result<GitFileStatus, String>,
    watch: Result<Option<GitWatchSubscription>, String>,
}

struct GitStatusResults {
    values: Vec<GitStatusResult>,
}

impl From<Vec<GitStatusRequestInput>> for GitStatusResults {
    fn from(requests: Vec<GitStatusRequestInput>) -> Self {
        let mut values = Vec::new();
        let mut repositories = HashMap::<PathBuf, (Repository, Vec<GitStatusRequestInput>)>::new();
        for request in requests {
            let repository = match request.repo_root.as_ref() {
                Some(root) => Ok(Repository::from(root.clone())),
                None => Repository::try_from(request.path.as_path()),
            };
            match repository {
                Ok(repository) => {
                    let key = PathBuf::from(PathIdentity::resolve(&repository.0));
                    repositories
                        .entry(key)
                        .or_insert_with(|| (repository, Vec::new()))
                        .1
                        .push(request);
                }
                Err(error) if bool::from(RepositoryQuery(&request.path)) => {
                    values.push(GitStatusResult {
                        identity: GitStatusRequestIdentity::from(&request),
                        status: Err(error.0),
                        watch: Ok(None),
                    });
                }
                Err(_) => {
                    let status = GitFileStatus::from(RepositoryQuery(&request.path));
                    values.push(GitStatusResult {
                        identity: GitStatusRequestIdentity::from(&request),
                        status: Ok(status),
                        watch: Ok(None),
                    });
                }
            }
        }
        for (_, (repository, requests)) in repositories {
            let prepare_watch = requests.iter().any(|request| request.prepare_watch);
            let watch = if prepare_watch {
                GitWatchSubscription::try_from(repository.0.as_path())
                    .map(Some)
                    .map_err(|error| error.0)
            } else {
                Ok(None)
            };
            let paths = requests
                .iter()
                .map(|request| request.path.clone())
                .collect::<Vec<_>>();
            match CatalogPage::<GitFileStatus>::try_from((repository.0.as_path(), paths.as_slice()))
                .map(|page| page.entries)
            {
                Ok(events) => {
                    for (request, mut status) in requests.into_iter().zip(events) {
                        if request.dirty {
                            status.file_status = match status.file_status {
                                FileStatus::Clean => FileStatus::Modified,
                                FileStatus::Staged => FileStatus::StagedModified,
                                value => value,
                            };
                        }
                        values.push(GitStatusResult {
                            identity: GitStatusRequestIdentity::from(&request),
                            status: Ok(status),
                            watch: watch.clone(),
                        });
                    }
                }
                Err(error) => {
                    for request in requests {
                        values.push(GitStatusResult {
                            identity: GitStatusRequestIdentity::from(&request),
                            status: Err(error.0.clone()),
                            watch: watch.clone(),
                        });
                    }
                }
            }
        }
        Self { values }
    }
}

fn file_added(
    trigger: On<Add<FileGit>>,
    mut files: Query<&mut FileGit>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let Ok(mut file) = files.get_mut(trigger.entity) else {
        return;
    };
    let refresh = GitStatusRefresh::from((
        file.bypass_change_detection(),
        Duration::ZERO,
        wake.as_deref().map(|wake| wake.0.clone()),
        true,
    ));
    commands.entity(trigger.entity).insert(refresh);
}

fn refresh_changed_sources(
    sources: Populated<(Entity, Ref<DiffSource>), (Changed<DiffSource>, With<FileGit>)>,
    mut files: Query<&mut FileGit>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, source) in &sources {
        if source.is_added() {
            continue;
        }
        let Ok(mut file) = files.get_mut(entity) else {
            continue;
        };
        let refresh = GitStatusRefresh::from((
            file.bypass_change_detection(),
            STATUS_DEBOUNCE,
            wake.clone(),
            false,
        ));
        commands.entity(entity).insert(refresh);
    }
}

fn start_refreshes(
    trigger: On<Insert<GitStatusRefresh>>,
    refreshes: Query<&GitStatusRefresh>,
    scheduler: Query<&GitStatusScheduler>,
) {
    let entity = trigger.entity;
    let Ok(refresh) = refreshes.get(entity) else {
        return;
    };
    let Ok(scheduler) = scheduler.single() else {
        return;
    };
    let _ = scheduler.sender.send(ScheduledGitStatusWake {
        target: entity,
        revision: refresh.revision,
        due: refresh.due,
        wake: refresh.wake.clone(),
    });
}

fn poll_refreshes(
    refreshes: Populated<(Entity, &GitStatusRefresh, Option<&DiffSource>), With<FileGit>>,
    mut files: Query<&mut FileGit>,
    mut commands: Commands,
) {
    for (entity, refresh, source) in &refreshes {
        if Instant::now() < refresh.due {
            continue;
        }
        commands.entity(entity).remove::<GitStatusRefresh>();
        let Ok(mut file) = files.get_mut(entity) else {
            continue;
        };
        if file.generation != refresh.revision {
            continue;
        }
        file.state.refresh_revision = file.state.refresh_revision.wrapping_add(1).max(1);
        let repo_root = (!refresh.discover_repository && !file.state.repo_root.is_empty())
            .then(|| PathBuf::from(&file.state.repo_root));
        let path = PathBuf::from(&file.state.path);
        let document = file.document;
        let prepare_watch = refresh.discover_repository || repo_root.is_none();
        commands.entity(entity).insert(PendingGitStatus {
            repo_root,
            path,
            document,
            revision: refresh.revision,
            dirty: source.is_some_and(|source| source.dirty),
            prepare_watch,
        });
    }
}

fn poll_tasks(
    mut tasks: Query<(Entity, &mut GitStatusTask)>,
    mut files: Query<&mut FileGit>,
    mut watch: Option<NonSendMut<GitWatch>>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let Some(output) = task.task.poll() else {
            continue;
        };
        let results = match output {
            Ok(results) => results,
            Err(_) => GitStatusResults {
                values: task
                    .requests
                    .iter()
                    .copied()
                    .map(|identity| GitStatusResult {
                        identity,
                        status: Err("Git status worker panicked".to_string()),
                        watch: Ok(None),
                    })
                    .collect(),
            },
        };
        for result in results.values {
            let Ok(mut file) = files.get_mut(result.identity.webview) else {
                continue;
            };
            if file.document != result.identity.document
                || file.generation != result.identity.revision
            {
                continue;
            }
            match result.status {
                Ok(status) => {
                    let path = status.path.clone();
                    let _ = FileGitStatusApplied::from((&mut *file, status));
                    let watch_error = match result.watch {
                        Ok(Some(subscription)) => {
                            if let Some(watch) = watch.as_deref_mut() {
                                let _ = SubscribedRepoRoot::from((
                                    watch,
                                    result.identity.webview,
                                    Path::new(&path),
                                    GitSubscriptionKind::File,
                                    subscription,
                                ));
                            }
                            None
                        }
                        Ok(None) => None,
                        Err(message) => Some(message),
                    };
                    if let Some(message) = watch_error {
                        file.state.message = message;
                    }
                    commands.trigger(FileDiffRefresh {
                        entity: result.identity.webview,
                    });
                }
                Err(message) => {
                    file.state.message = message;
                }
            }
        }
        commands.entity(entity).despawn();
    }
}

fn cancel_stale_tasks(
    refreshes: Query<
        Entity,
        (
            Or<(With<GitStatusRefresh>, With<PendingGitStatus>)>,
            Without<FileGit>,
        ),
    >,
    tasks: Query<(Entity, &GitStatusTask)>,
    files: Query<&FileGit>,
    mut commands: Commands,
) {
    for entity in &refreshes {
        commands
            .entity(entity)
            .remove::<(GitStatusRefresh, PendingGitStatus)>();
    }
    for (entity, task) in &tasks {
        let current = task.requests.iter().any(|identity| {
            files.get(identity.webview).is_ok_and(|file| {
                file.document == identity.document && file.generation == identity.revision
            })
        });
        if !current {
            commands.entity(entity).despawn();
        }
    }
}

fn submit_requests(
    pending: Query<(Entity, &PendingGitStatus)>,
    tasks: Query<&GitStatusTask>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    runtime: Res<Runtime>,
    mut commands: Commands,
) {
    let active: HashSet<Option<PathBuf>> = tasks.iter().map(|task| task.key.clone()).collect();
    let mut batches: HashMap<Option<PathBuf>, Vec<GitStatusRequestInput>> = HashMap::new();
    for (webview, request) in &pending {
        let key = request
            .repo_root
            .as_ref()
            .map(|root| PathBuf::from(PathIdentity::lexical(root)));
        if active.contains(&key) {
            continue;
        }
        batches.entry(key).or_default().push(GitStatusRequestInput {
            webview,
            path: request.path.clone(),
            document: request.document,
            revision: request.revision,
            dirty: request.dirty,
            repo_root: request.repo_root.clone(),
            prepare_watch: request.prepare_watch,
        });
    }
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (key, requests) in batches {
        let identities = requests
            .iter()
            .map(GitStatusRequestIdentity::from)
            .collect::<Vec<_>>();
        let pending = identities
            .iter()
            .map(|identity| identity.webview)
            .collect::<Vec<_>>();
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || GitStatusResults::from(requests))
            .ok()
        else {
            continue;
        };
        for webview in pending {
            commands.entity(webview).remove::<PendingGitStatus>();
        }
        commands.spawn(GitStatusTask {
            key,
            requests: identities,
            task,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::{Arc, mpsc};
    use std::task::Wake;

    use super::*;

    struct TestWake(mpsc::Sender<()>);

    impl Wake for TestWake {
        fn wake(self: Arc<Self>) {
            let _ = self.0.send(());
        }
    }

    #[test]
    fn changed_diff_source_schedules_debounce_wake_in_same_frame() {
        let (tx, rx) = mpsc::channel();
        let mut app = App::new();
        app.add_plugins((vmux_ecs::UiIpcPlugin, super::super::StatusPlugin))
            .insert_resource(vmux_ecs::JobWake(Arc::new(TestWake(tx)).into()));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sample.rs");
        fs::write(&file, "fn main() {}\n").unwrap();
        let entity = app
            .world_mut()
            .spawn((
                FileGit::from((&file, 1)),
                DiffSource {
                    content: "fn main() {}\n".into(),
                    dirty: false,
                },
            ))
            .id();
        app.update();
        while rx.try_recv().is_ok() {}
        app.world_mut().get_mut::<DiffSource>(entity).unwrap().dirty = true;
        app.update();
        rx.recv_timeout(STATUS_DEBOUNCE + Duration::from_secs(2))
            .expect("debounced status wake must fire without an extra frame");
    }
}
