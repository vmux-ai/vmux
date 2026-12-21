use crate::core::command::GitCommand;
pub(crate) use crate::core::{repository, worktree};
use crate::event::{
    GitBranchDraftRequest, GitBranchPromptCloseRequest, GitBranchPromptOpenRequest,
    GitBranchSubmitRequest, GitCommitDraftRequest, GitCommitSubmitRequest, GitConfigEditRequest,
    GitUpdateCheckRequest,
};
use crate::host::catalog::CatalogPlugin;
use crate::host::changes::ChangesPlugin;
use crate::host::controller::ControllerPlugin;
#[cfg(feature = "desktop")]
pub use crate::host::desktop::GitPlugin;
use crate::host::diff::DiffPlugin;
use crate::host::directory::DirectoryPlugin;
use crate::host::job_runner::JobPlugin;
use crate::host::repository_provision::RepositoryProvisionPlugin;
use crate::host::status::StatusPlugin;
use crate::host::watch::WatchPlugin;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
pub use diff::GitDiffSource;
pub use read::SourceIdentity as RepositorySource;
pub use repository::GitError;
pub use repository_provision::{
    RepositoryProvisionCompleted, RepositoryProvisionOperation, RepositoryProvisionRequest,
};
pub use runtime::{GitRuntime, GitRuntimeOps, GitTask};
pub use status::{FileGit, FileGitOps};
use vmux_ecs::{CheckUpdatesRequest, JobWake, PageOpenRequest, PageOpenTarget, UiEvent, UiPlugin};
use vmux_feature::manifest::FeaturePlugin;
pub use watch::{RepoInfoCache, RepoInfoCacheMut, RepoInfoCacheOps};

mod catalog;
mod changes;
mod controller;
#[cfg(feature = "desktop")]
mod desktop;
mod diff;
mod directory;
mod job;
mod job_runner;
mod read;
#[cfg(feature = "desktop")]
mod repository_picker;
mod repository_provision;
mod review;
mod runtime;
mod state;
mod status;
pub(crate) mod watch;

mod repository_summary;

pub struct GitHostPlugin;

impl Plugin for GitHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .init_resource::<GitRuntime>()
            .add_observer(normalize)
            .add_message::<CheckUpdatesRequest>()
            .add_message::<PageOpenRequest>()
            .add_plugins(UiPlugin::events::<(
                GitConfigEditRequest,
                GitUpdateCheckRequest,
                GitBranchPromptOpenRequest,
                GitBranchPromptCloseRequest,
                GitBranchDraftRequest,
                GitBranchSubmitRequest,
                GitCommitDraftRequest,
                GitCommitSubmitRequest,
            )>())
            .add_observer(config_edit_request)
            .add_observer(update_check_request)
            .add_systems(Update, poll_config_edits)
            .configure_sets(
                Update,
                (
                    GitUpdateSet::Watch,
                    GitUpdateSet::Status,
                    GitUpdateSet::Catalog,
                    GitUpdateSet::Diff,
                    GitUpdateSet::Jobs,
                )
                    .chain(),
            )
            .add_plugins((
                WatchPlugin,
                StatusPlugin,
                state::StatePlugin,
                ControllerPlugin,
                JobPlugin,
                ChangesPlugin,
                CatalogPlugin,
                DiffPlugin,
                DirectoryPlugin,
                RepositoryProvisionPlugin,
                review::ReviewPlugin,
                repository_summary::SummaryPlugin,
            ));
    }
}

fn normalize(
    event: On<Insert<vmux_ecs::PageMetadata>>,
    mut pages: Query<&mut vmux_ecs::PageMetadata>,
) {
    let Ok(mut page) = pages.get_mut(event.entity) else {
        return;
    };
    if !page.url.starts_with(crate::GitUrl::LEGACY_PAGE_URL) {
        return;
    }
    let next = match crate::GitUrl::parse(&page.url) {
        Some(path) => crate::GitUrl::from_path_preserving_commit(&path, &page.url)
            .map(|url| vmux_api::page_location::PageLocationUiState::from_url(&page.url).url(&url)),
        None => Some(crate::GIT_PAGE_URL.to_string()),
    };
    if let Some(url) = next {
        page.url = url;
    }
}

#[vmux_ecs::system_set]
enum GitUpdateSet {
    Watch,
    Status,
    Catalog,
    Diff,
    Jobs,
}

fn config_edit_request(
    trigger: On<UiEvent<GitConfigEditRequest>>,
    child_of: Query<&ChildOf>,
    runtime: Res<GitRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let target = child_of
        .get(trigger.event().page)
        .ok()
        .and_then(|stack| child_of.get(stack.parent()).ok())
        .map(|pane| PageOpenTarget::NewStackInPane(pane.parent()))
        .unwrap_or(PageOpenTarget::ActiveStack);
    let repo_root = std::path::PathBuf::from(trigger.event().payload.repo_root.clone());
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    let Some(task) = GitRuntimeOps(&runtime).spawn(wake, move || {
        let (stdout, stderr, ok) = GitCommand::read(
            &repo_root,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "config",
            ],
        )?;
        if !ok {
            return Err(GitCommand::error(&stdout, &stderr));
        }
        let path = stdout.trim();
        if path.is_empty() {
            return Err(GitError("git config path is empty".to_string()));
        }
        Ok(std::path::PathBuf::from(path))
    }) else {
        return;
    };
    commands.spawn(GitConfigOpenTask { target, task });
}

#[derive(Component)]
struct GitConfigOpenTask {
    target: PageOpenTarget,
    task: GitTask<Result<std::path::PathBuf, GitError>>,
}

fn poll_config_edits(
    mut tasks: Query<(Entity, &mut GitConfigOpenTask)>,
    mut page_open: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    for (entity, mut open) in &mut tasks {
        let Some(result) = open.task.poll() else {
            continue;
        };
        commands.entity(entity).despawn();
        let Ok(Ok(path)) = result else {
            continue;
        };
        let Ok(url) = url::Url::from_file_path(path) else {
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
    _trigger: On<UiEvent<GitUpdateCheckRequest>>,
    mut requests: MessageWriter<CheckUpdatesRequest>,
) {
    requests.write(CheckUpdatesRequest::default());
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Wake, Waker};
    use std::time::{Duration, Instant};

    use vmux_api::{BinEvent, PageReady, UiState as _, UiStateFrame};
    use vmux_ecs::{PagePresented, UiEmitEvent, UiReceiveRaw, UiSurface};

    use super::repository::test_repo;
    use super::*;
    use crate::event::{GitRepositoryRequest, GitStageRequest};
    use crate::state::GitUiState;

    #[derive(Resource, Default)]
    struct RecordedGitState {
        current: Option<GitUiState>,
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
        if event.id != GitUiState::id() {
            return;
        }
        event.receipt.mark_delivered();
        let mut aligned = rkyv::util::AlignedVec::<16>::new();
        aligned.extend_from_slice(vmux_ecs::UiEmitEventOps(event).payload());
        let frame = rkyv::from_bytes::<
            UiStateFrame<GitUiState, <GitUiState as vmux_api::UiState>::Update>,
            rkyv::rancor::Error,
        >(&aligned)
        .expect("git ui state frame");
        let previous = recorded.current.take();
        recorded.current = Some(match frame {
            UiStateFrame::Snapshot(state) => state,
            UiStateFrame::Updates(updates) => GitUiState::from_updates(previous, updates),
        });
    }

    #[test]
    fn legacy_workspace_routes_drop_the_embedded_locator_and_branch() {
        let old =
            "vmux://git/branch-changes/file:%2F%2F%2FUsers%2Fme%2Fa%2520repo/feature%2Fui#diff-123";
        let mut app = App::new();
        app.add_observer(normalize);
        let entity = app
            .world_mut()
            .spawn(vmux_ecs::PageMetadata {
                title: "Git".to_string(),
                url: old.to_string(),
                ..Default::default()
            })
            .id();
        assert_eq!(
            app.world()
                .get::<vmux_ecs::PageMetadata>(entity)
                .map(|page| page.url.as_str()),
            Some("git:///Users/me/a%20repo?view=branch-changes#diff-123")
        );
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
        app.add_plugins((GitHostPlugin, vmux_ecs::ScheduleExecutorPlugin::default()))
            .insert_resource(JobWake(Waker::from(Arc::new(CounterWake(Arc::clone(
                &wakes,
            ))))))
            .insert_non_send(watch::GitWatch::test())
            .init_resource::<RecordedGitState>()
            .add_observer(record_emit);
        app.finish();
        app.cleanup();
        app.update();

        let page_url = crate::GitUrl::from_path(repo.path()).expect("git url");
        let mut surface = UiSurface::new(
            crate::GIT_PAGE_URL,
            "Git",
            &[
                PageReady::PERMISSION,
                GitUiState::PERMISSION,
                GitRepositoryRequest::PERMISSION,
                GitStageRequest::PERMISSION,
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
            &GitRepositoryRequest::at(repo.path().to_string_lossy().into_owned()),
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
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(wakes.load(Ordering::SeqCst) > 0);

        let stage_request = GitStageRequest {
            repo_root,
            path: file.to_string_lossy().into_owned(),
            path_bytes,
        };
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "vmux://denied/",
            (1, 1, 1),
            &stage_request,
        ));
        for _ in 0..5 {
            app.update();
            std::thread::sleep(Duration::from_millis(5));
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
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
