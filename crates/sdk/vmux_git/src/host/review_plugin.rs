use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use url::Url;
use vmux_ecs::{
    CheckUpdatesRequest, JobWake, PageMetadata, PageOpenRequest, PageOpenTarget, UiEvent, UiPlugin,
};

use crate::core::command::{CommandOutput, CommandText};
use crate::core::repository::GitError;
use crate::event::{
    BranchDraftRequest, BranchPromptCloseRequest, BranchPromptOpenRequest, BranchSubmitRequest,
    CommitDraftRequest, CommitSubmitRequest, ConfigEditRequest, UpdateCheckRequest,
};
use crate::{NormalizedLegacyRoute, RouteCodec};

use super::GitPlugin;
use super::catalog::CatalogPlugin;
use super::changes::ChangesPlugin;
use super::controller::ControllerPlugin;
use super::diff::DiffPlugin;
use super::directory::DirectoryPlugin;
use super::job_runner::JobPlugin;
use super::repository_picker::RepositoryPickerPlugin;
use super::repository_summary::SummaryPlugin;
use super::review::ReviewPlugin;
use super::runtime::{GitTask, Runtime};
use super::state::StatePlugin;
use super::status::StatusPlugin;

#[derive(Default)]
pub struct GitReviewPlugin {
    pub routes: RouteCodec,
}

impl Plugin for GitReviewPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut().spawn(self.routes);
        app.add_message::<CheckUpdatesRequest>()
            .add_message::<PageOpenRequest>()
            .add_observer(normalize_route)
            .add_observer(config_edit_request)
            .add_observer(update_check_request)
            .add_systems(Update, poll_config_edits)
            .add_plugins((
                GitPlugin,
                UiPlugin::events::<(
                    ConfigEditRequest,
                    UpdateCheckRequest,
                    BranchPromptOpenRequest,
                    BranchPromptCloseRequest,
                    BranchDraftRequest,
                    BranchSubmitRequest,
                    CommitDraftRequest,
                    CommitSubmitRequest,
                )>(),
                RepositoryPickerPlugin,
                StatusPlugin,
                StatePlugin,
                ControllerPlugin,
                JobPlugin,
                ChangesPlugin,
                CatalogPlugin,
                DiffPlugin,
                DirectoryPlugin,
                ReviewPlugin,
                SummaryPlugin,
            ));
    }
}

fn normalize_route(
    event: On<Insert<PageMetadata>>,
    mut pages: Query<&mut PageMetadata>,
    routes: Query<&RouteCodec>,
) {
    let Ok(mut page) = pages.get_mut(event.entity) else {
        return;
    };
    let routes = routes.iter().next().copied().unwrap_or_default();
    if let Some(url) = NormalizedLegacyRoute::from((routes, page.url.as_str())).0 {
        page.url = url;
    }
}

fn config_edit_request(
    trigger: On<UiEvent<ConfigEditRequest>>,
    child_of: Query<&ChildOf>,
    runtime: Res<Runtime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let target = child_of
        .get(trigger.event().page)
        .ok()
        .and_then(|stack| child_of.get(stack.parent()).ok())
        .map(|pane| PageOpenTarget::NewStackInPane(pane.parent()))
        .unwrap_or(PageOpenTarget::ActiveStack);
    let repo_root = PathBuf::from(trigger.event().payload.repo_root.clone());
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    let Ok(task) = GitTask::try_from((&runtime.interactive, wake, move || {
        let (stdout, stderr, ok) = CommandText::from(CommandOutput::try_from((
            repo_root.as_path(),
            [
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "config",
            ]
            .as_slice(),
        ))?)
        .0;
        if !ok {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
        }
        let path = stdout.trim();
        if path.is_empty() {
            return Err(GitError("git config path is empty".to_string()));
        }
        Ok(PathBuf::from(path))
    })) else {
        return;
    };
    commands.spawn(GitConfigOpenTask { target, task });
}

#[derive(Component)]
struct GitConfigOpenTask {
    target: PageOpenTarget,
    task: GitTask<Result<PathBuf, GitError>>,
}

fn poll_config_edits(
    mut tasks: Query<(Entity, &mut GitConfigOpenTask)>,
    mut page_open: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    for (entity, mut open) in &mut tasks {
        let Some(result) = open.task.next() else {
            continue;
        };
        commands.entity(entity).despawn();
        let Ok(Ok(path)) = result else {
            continue;
        };
        let Ok(url) = Url::from_file_path(path) else {
            continue;
        };
        page_open.write(PageOpenRequest {
            target: open.target.clone(),
            url: url.to_string(),
            request_id: None,
        });
    }
}

fn update_check_request(
    _trigger: On<UiEvent<UpdateCheckRequest>>,
    mut requests: MessageWriter<CheckUpdatesRequest>,
) {
    requests.write(CheckUpdatesRequest::default());
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Wake, Waker};
    use std::thread;
    use std::time::{Duration, Instant};

    use rkyv::rancor::Error as RkyvError;
    use rkyv::util::AlignedVec;
    use vmux_api::{BinEvent, PageReady, UiState, UiStateFrame};
    use vmux_ecs::time::TimePlugin;
    use vmux_ecs::{
        PagePresented, ScheduleExecutorPlugin, UiEmitEvent, UiIpcPlugin, UiReceiveRaw, UiSurface,
    };

    use super::*;
    use crate::core::repository::test_repo;
    use crate::event::{RepositoryRequest, StageRequest};
    use crate::host::watch;
    use crate::state::RepositoryUiState;

    #[derive(Resource, Default)]
    struct RecordedGitState {
        current: Option<RepositoryUiState>,
    }

    struct CounterWake(Arc<AtomicUsize>);

    impl Wake for CounterWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn record_emit(trigger: On<UiEmitEvent>, mut recorded: ResMut<RecordedGitState>) {
        let event = trigger.event();
        if event.id != RepositoryUiState::id() {
            return;
        }
        event.receipt.mark_delivered();
        let mut aligned = AlignedVec::<16>::new();
        aligned.extend_from_slice(event.payload.as_ref());
        let frame = rkyv::from_bytes::<
            UiStateFrame<RepositoryUiState, <RepositoryUiState as UiState>::Update>,
            RkyvError,
        >(&aligned)
        .expect("git ui state frame");
        let previous = recorded.current.take();
        recorded.current = Some(match frame {
            UiStateFrame::Snapshot(state) => state,
            UiStateFrame::Updates(updates) => RepositoryUiState::from_updates(previous, updates),
        });
    }

    #[test]
    fn headless_git_host_loads_and_stages_via_ui_ipc_and_job_wake() {
        let repo = test_repo::init();
        let file = test_repo::write(repo.path(), "tracked.txt", "before\n");
        test_repo::run(repo.path(), &["add", "tracked.txt"]);
        test_repo::run(repo.path(), &["commit", "-qm", "initial"]);
        test_repo::write(repo.path(), "tracked.txt", "after\n");

        let wakes = Arc::new(AtomicUsize::new(0));
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            UiIpcPlugin,
            vmux_job::JobsPlugin,
            GitReviewPlugin::default(),
            ScheduleExecutorPlugin::default(),
        ))
        .insert_resource(JobWake(Waker::from(Arc::new(CounterWake(Arc::clone(
            &wakes,
        ))))))
        .insert_non_send(watch::GitWatch::test())
        .init_resource::<RecordedGitState>()
        .add_observer(record_emit);
        app.finish();
        app.cleanup();
        app.update();

        let routes = crate::RouteCodec::default();
        let page_url = crate::BuiltRoute::from((routes, repo.path()))
            .0
            .expect("repo url");
        let mut surface = UiSurface::new(
            crate::DEFAULT_ROUTE_PREFIX,
            "Git",
            &[
                PageReady::PERMISSION,
                RepositoryUiState::PERMISSION,
                RepositoryRequest::PERMISSION,
                StageRequest::PERMISSION,
            ],
        )
        .owning_subtree();
        surface.metadata.url = page_url.clone();
        let page = app.world_mut().spawn((surface, PagePresented)).id();

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            &page_url,
            (1, 1, 1),
            &PageReady {},
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            &page_url,
            (1, 1, 1),
            &RepositoryRequest::from(repo.path().to_string_lossy().into_owned()),
        ));

        let deadline = Instant::now() + Duration::from_secs(5);
        let (repo_root, path_bytes) = loop {
            app.update();
            if let Some(state) = &app.world().resource::<RecordedGitState>().current
                && let Some(repository) = &state.snapshot.repository
                && !state.snapshot.loading
                && let Some(entry) = repository
                    .files
                    .iter()
                    .find(|entry| entry.path == "tracked.txt")
            {
                assert!(entry.unstaged);
                assert!(!entry.staged);
                break (repository.repo_root.clone(), entry.path_bytes.clone());
            }
            assert!(Instant::now() < deadline, "headless git load timed out");
            thread::sleep(Duration::from_millis(5));
        };
        assert!(wakes.load(Ordering::SeqCst) > 0);

        let stage_request = StageRequest {
            repo_root,
            path: file.to_string_lossy().into_owned(),
            path_bytes,
        };
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "denied://",
            (1, 1, 1),
            &stage_request,
        ));
        for _ in 0..5 {
            app.update();
            thread::sleep(Duration::from_millis(5));
        }
        let still_unstaged = app
            .world()
            .resource::<RecordedGitState>()
            .current
            .as_ref()
            .and_then(|state| state.snapshot.repository.as_ref())
            .and_then(|repo| repo.files.iter().find(|entry| entry.path == "tracked.txt"))
            .is_some_and(|entry| entry.unstaged && !entry.staged);
        assert!(still_unstaged);

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            &page_url,
            (1, 1, 1),
            &stage_request,
        ));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            let staged = app
                .world()
                .resource::<RecordedGitState>()
                .current
                .as_ref()
                .and_then(|state| state.snapshot.repository.as_ref())
                .and_then(|repo| repo.files.iter().find(|entry| entry.path == "tracked.txt"))
                .is_some_and(|entry| entry.staged && !entry.unstaged);
            if staged {
                break;
            }
            assert!(Instant::now() < deadline, "headless git stage timed out");
            thread::sleep(Duration::from_millis(5));
        }
    }
}
