use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{FileUiStateUpdates, FileUiStateWrite};
use vmux_path::PathIdentity;

use crate::event::{FileStatus, GitFileStatus};

use super::super::GitDiffSource;
use super::super::diff::FileDiffRefresh;
use super::super::repository::{GitRepository, RepositoryQuery};
use super::super::runtime::{GitRuntime, GitTask};
use super::super::watch::{GitWatch, GitWatchSubscription};
use super::debounce::{GitStatusScheduler, ScheduledGitStatusWake};
use super::{FileGit, FileGitStatusApplied, STATUS_DEBOUNCE, StatusSet};

pub(super) struct StatusSchedulerPlugin;

impl Plugin for StatusSchedulerPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(file_added)
            .add_observer(start_refreshes)
            .add_systems(
                Update,
                (
                    refresh_changed_sources,
                    bevy_ecs::schedule::ApplyDeferred,
                    poll_refreshes,
                    cancel_stale_tasks,
                    bevy_ecs::schedule::ApplyDeferred,
                    poll_tasks,
                )
                    .chain()
                    .in_set(StatusSet::Refresh),
            )
            .add_systems(
                Update,
                (dispatch_requests, publish_file_state)
                    .chain()
                    .in_set(StatusSet::Dispatch),
            );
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
    pub(super) wake: Option<std::task::Waker>,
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

impl GitStatusRequestInput {
    fn identity(&self) -> GitStatusRequestIdentity {
        GitStatusRequestIdentity {
            webview: self.webview,
            document: self.document,
            revision: self.revision,
        }
    }

    fn non_repository(self) -> GitStatusResult {
        let status = RepositoryQuery(&self.path).non_repository_status();
        GitStatusResult {
            identity: self.identity(),
            status: Ok(status),
            watch: Ok(None),
        }
    }

    fn failed(self, message: String) -> GitStatusResult {
        GitStatusResult {
            identity: self.identity(),
            status: Err(message),
            watch: Ok(None),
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

impl GitStatusResults {
    fn read(requests: Vec<GitStatusRequestInput>) -> Self {
        let mut values = Vec::new();
        let mut repositories =
            HashMap::<PathBuf, (GitRepository, Vec<GitStatusRequestInput>)>::new();
        for request in requests {
            let repository = match request.repo_root.as_ref() {
                Some(root) => Ok(GitRepository::at(root.clone())),
                None => GitRepository::discover(&request.path),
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
                Err(error) if RepositoryQuery(&request.path).has_repository() => {
                    values.push(request.failed(error.0));
                }
                Err(_) => values.push(request.non_repository()),
            }
        }
        for (_, (repository, requests)) in repositories {
            values.extend(Self::read_repository(repository, requests));
        }
        Self { values }
    }

    fn read_repository(
        repository: GitRepository,
        requests: Vec<GitStatusRequestInput>,
    ) -> Vec<GitStatusResult> {
        let prepare_watch = requests.iter().any(|request| request.prepare_watch);
        let watch = if prepare_watch {
            GitWatchSubscription::read(&repository.0)
                .map(Some)
                .map_err(|error| error.0)
        } else {
            Ok(None)
        };
        let paths = requests
            .iter()
            .map(|request| request.path.clone())
            .collect::<Vec<_>>();
        match crate::core::repository::GitCatalogPage::statuses(&repository.0, &paths) {
            Ok(events) => requests
                .into_iter()
                .zip(events)
                .map(|(request, mut status)| {
                    if request.dirty {
                        status.file_status = match status.file_status {
                            FileStatus::Clean => FileStatus::Modified,
                            FileStatus::Staged => FileStatus::StagedModified,
                            value => value,
                        };
                    }
                    GitStatusResult {
                        identity: request.identity(),
                        status: Ok(status),
                        watch: watch.clone(),
                    }
                })
                .collect(),
            Err(error) => requests
                .into_iter()
                .map(|request| GitStatusResult {
                    identity: request.identity(),
                    status: Err(error.0.clone()),
                    watch: watch.clone(),
                })
                .collect(),
        }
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
    sources: Populated<(Entity, Ref<GitDiffSource>), (Changed<GitDiffSource>, With<FileGit>)>,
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
    refreshes: Populated<(Entity, &GitStatusRefresh, Option<&GitDiffSource>), With<FileGit>>,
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
                        Ok(Some(subscription)) => watch.as_deref_mut().and_then(|watch| {
                            watch
                                .subscribe_file(
                                    result.identity.webview,
                                    Path::new(&path),
                                    subscription,
                                )
                                .err()
                                .map(|error| error.0)
                        }),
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

type OrphanedGitStatusFilter = (
    Or<(With<GitStatusRefresh>, With<PendingGitStatus>)>,
    Without<FileGit>,
);

fn cancel_stale_tasks(
    refreshes: Query<Entity, OrphanedGitStatusFilter>,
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

fn dispatch_requests(
    pending: Query<(Entity, &PendingGitStatus)>,
    tasks: Query<&GitStatusTask>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    runtime: Res<GitRuntime>,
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
            .map(GitStatusRequestInput::identity)
            .collect::<Vec<_>>();
        let pending = identities
            .iter()
            .map(|identity| identity.webview)
            .collect::<Vec<_>>();
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || GitStatusResults::read(requests))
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

fn publish_file_state(
    files: Query<(Entity, &FileGit), Changed<FileGit>>,
    pages: Query<(), With<FileUiStateUpdates>>,
    mut commands: Commands,
) {
    for (entity, file) in &files {
        if pages.contains(entity) {
            commands.trigger(FileUiStateWrite::from_event(entity, &file.state));
        }
    }
}

#[cfg(test)]
mod tests {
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
        std::fs::write(&file, "fn main() {}\n").unwrap();
        let entity = app
            .world_mut()
            .spawn((
                FileGit::new(&file, 1),
                GitDiffSource {
                    content: "fn main() {}\n".into(),
                    dirty: false,
                },
            ))
            .id();
        app.update();
        while rx.try_recv().is_ok() {}
        app.world_mut()
            .get_mut::<GitDiffSource>(entity)
            .unwrap()
            .dirty = true;
        app.update();
        rx.recv_timeout(STATUS_DEBOUNCE + Duration::from_secs(2))
            .expect("debounced status wake must fire without an extra frame");
    }
}
