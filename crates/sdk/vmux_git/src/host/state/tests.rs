use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;

use bevy_ecs::system::SystemState;

use super::super::diff::{GitBranchFilesQuery, GitDiffQuery};
use super::*;
use crate::event::{DiffKind, DiffLine};
use crate::host::job_runner::GitJob;
use crate::host::repository::{RepositorySnapshot as SnapshotLoader, RepositorySummary, test_repo};
use crate::host::watch::{GitSubscriptionKind, GitWatch, GitWatchSubscription, SubscribedRepoRoot};
use crate::state::CatalogProgress;

fn line(kind: DiffKind, number: u32) -> DiffLine {
    DiffLine {
        kind,
        old_no: Some(number),
        new_no: Some(number),
        hunk: None,
        spans: Vec::new(),
    }
}

struct CachedPages(App);

impl CachedPages {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((vmux_ecs::UiIpcPlugin, StatePlugin));
        Self(app)
    }

    fn state(path: &Path) -> GitState {
        let repository = RepositorySummary::try_from(SnapshotLoader(path))
            .unwrap()
            .snapshot;
        GitState {
            snapshot: PageSnapshot {
                workspace: path.to_string_lossy().into_owned(),
                repository: Some(repository),
                loading: false,
                ..Default::default()
            },
        }
    }

    fn park(&mut self, state: GitState, controller: PageControllerState) -> Entity {
        let page = self.0.world_mut().spawn((state, controller)).id();
        self.0.world_mut().entity_mut(page).remove::<GitState>();
        self.0.update();
        page
    }

    fn restore(
        &mut self,
        path: &Path,
    ) -> Option<(
        CachedGitPage,
        Option<GitDiffQuery>,
        Option<GitBranchFilesQuery>,
    )> {
        self.0.world_mut().flush();
        let mut context = SystemState::<Query<RetainedPageData>>::new(self.0.world_mut());
        let mut entries = context.get_mut(self.0.world_mut()).unwrap();
        RestoredPage::try_from((&mut entries, path.to_string_lossy().as_ref()))
            .ok()
            .map(|restored| (restored.cached, restored.diff, restored.branch_files))
    }
}

#[test]
fn removed_git_page_is_restored_by_repository_alias() {
    let repo = test_repo::init();
    let child = repo.path().join("client");
    fs::create_dir(&child).unwrap();
    let mut pages = CachedPages::new();
    let mut state = CachedPages::state(repo.path());
    state.snapshot.repository.as_mut().unwrap().path = child.to_string_lossy().into_owned();
    pages.park(
        state,
        PageControllerState {
            selected_branch: "main".into(),
            ..Default::default()
        },
    );

    let restored = pages.restore(&child).unwrap().0;
    assert_eq!(restored.snapshot.repository.unwrap().branch, "main");
    assert!(restored.snapshot.loading);
    assert_eq!(restored.controller.selected_branch, "main");
    assert!(pages.restore(&child).is_some());
}

#[test]
fn removed_git_page_moves_its_watch_subscription_into_retention() {
    let repo = test_repo::init();
    let mut pages = CachedPages::new();
    pages.0.insert_non_send(GitWatch::test());
    let page = pages
        .0
        .world_mut()
        .spawn(CachedPages::state(repo.path()))
        .id();
    let prepared = GitWatchSubscription::try_from(repo.path()).unwrap();
    let _ = SubscribedRepoRoot::from((
        &mut *pages.0.world_mut().non_send_mut::<GitWatch>(),
        page,
        repo.path(),
        GitSubscriptionKind::Page,
        prepared,
    ));
    pages.0.world_mut().entity_mut(page).remove::<GitState>();

    let restored = pages.restore(repo.path()).unwrap().0;
    assert!(restored.watch.is_some());
    assert!(
        !pages
            .0
            .world()
            .non_send::<GitWatch>()
            .has_subscription(page)
    );
    assert!(pages.restore(repo.path()).unwrap().0.watch.is_none());
}

#[test]
fn removing_git_state_cancels_queued_jobs_before_reuse() {
    let repo = test_repo::init();
    let mut pages = CachedPages::new();
    let page = pages
        .0
        .world_mut()
        .spawn(CachedPages::state(repo.path()))
        .id();
    let job = pages.0.world_mut().spawn(GitJob { webview: page }).id();
    pages.0.world_mut().entity_mut(page).remove::<GitState>();
    pages.0.update();
    assert!(pages.0.world().get_entity(job).is_err());
}

#[test]
fn retained_page_drops_transient_work_and_incomplete_queries() {
    let repo = test_repo::init();
    let mut pages = CachedPages::new();
    let mut state = CachedPages::state(repo.path());
    state.snapshot.fetching = true;
    state.snapshot.diff_loading = true;
    state.snapshot.branch_files_loading = true;
    state.snapshot.local_branches.loading = true;
    state.snapshot.local_branches.failed = true;
    state.snapshot.message = "stale error".into();
    let page = pages
        .0
        .world_mut()
        .spawn((
            state,
            PageControllerState {
                confirm_discard: b"file.txt".to_vec(),
                branch_prompt: Some(crate::state::BranchPrompt::Create {
                    base: "main".into(),
                }),
                commit_pending: "pending".into(),
                ..Default::default()
            },
            GitDiffQuery::for_test(7),
            GitBranchFilesQuery::for_test(11),
        ))
        .id();
    pages.0.world_mut().entity_mut(page).remove::<GitState>();

    let (restored, diff, branch_files) = pages.restore(repo.path()).unwrap();
    assert!(restored.snapshot.loading);
    assert!(!restored.snapshot.fetching);
    assert!(!restored.snapshot.diff_loading);
    assert!(!restored.snapshot.branch_files_loading);
    assert!(!restored.snapshot.local_branches.loading);
    assert!(!restored.snapshot.local_branches.failed);
    assert!(restored.snapshot.message.is_empty());
    assert!(restored.controller.confirm_discard.is_empty());
    assert!(restored.controller.branch_prompt.is_none());
    assert!(restored.controller.commit_pending.is_empty());
    assert!(diff.is_none());
    assert!(branch_files.is_none());
}

#[test]
fn repeated_reopens_keep_the_cached_diff() {
    let repo = test_repo::init();
    let mut pages = CachedPages::new();
    let mut state = CachedPages::state(repo.path());
    let viewport = crate::event::GitDiffViewport {
        generation: 7,
        revision: 2,
        first_line: 0,
        total_lines: 1,
        has_more: false,
        lines: vec![line(DiffKind::Add, 1)],
        markers: Vec::new(),
        error: String::new(),
    };
    state.snapshot.diff_viewport = Some(viewport.clone());
    pages.park(state, PageControllerState::default());
    assert_eq!(
        pages.restore(repo.path()).unwrap().0.snapshot.diff_viewport,
        Some(viewport.clone())
    );
    assert_eq!(
        pages.restore(repo.path()).unwrap().0.snapshot.diff_viewport,
        Some(viewport)
    );
}

#[cfg(unix)]
#[test]
fn retained_page_rejects_a_retargeted_symlink() {
    let first = test_repo::init();
    let second = test_repo::init();
    let parent = tempfile::tempdir().unwrap();
    let alias = parent.path().join("repository");
    symlink(first.path(), &alias).unwrap();
    let mut pages = CachedPages::new();
    let mut state = CachedPages::state(&alias);
    state.snapshot.workspace = alias.to_string_lossy().into_owned();
    pages.park(state, PageControllerState::default());
    fs::remove_file(&alias).unwrap();
    symlink(second.path(), &alias).unwrap();
    assert!(pages.restore(&alias).is_none());
}

#[test]
fn retained_pages_evict_the_least_recently_used_repository() {
    let repositories = [
        test_repo::init(),
        test_repo::init(),
        test_repo::init(),
        test_repo::init(),
        test_repo::init(),
    ];
    let mut pages = CachedPages::new();
    for repository in &repositories[..4] {
        pages.park(
            CachedPages::state(repository.path()),
            PageControllerState::default(),
        );
    }
    assert!(pages.restore(repositories[0].path()).is_some());
    pages.park(
        CachedPages::state(repositories[4].path()),
        PageControllerState::default(),
    );
    assert!(pages.restore(repositories[1].path()).is_none());
    assert!(pages.restore(repositories[0].path()).is_some());
    assert!(pages.restore(repositories[4].path()).is_some());
}

#[test]
fn repository_matches_requested_path_and_discovered_root_only() {
    let request = RepositoryRequest {
        page: Entity::PLACEHOLDER,
        path: "/tmp/repository/project".into(),
        label: "project".into(),
        branch: "main".into(),
        commit: String::new(),
        request_id: 0,
    };
    let mut repository = RepositorySnapshot::from(&request);
    repository.repo_root = "/tmp/repository".into();
    let state = GitState {
        snapshot: PageSnapshot {
            workspace: "/tmp/repository".into(),
            repository: Some(repository),
            loading: false,
            ..Default::default()
        },
    };

    assert!(WorkspaceMatch::from((&state.snapshot, "/tmp/repository/./project")).0);
    assert!(WorkspaceMatch::from((&state.snapshot, "/tmp/repository")).0);
    assert!(!WorkspaceMatch::from((&state.snapshot, "/tmp/repository/other")).0);
}

#[test]
fn workspace_reset_preserves_the_repository_epoch() {
    let mut state = GitState::from(("/tmp/repository".to_string(), 7));
    let request = RepositoryRequest::from((Entity::PLACEHOLDER, "/tmp/repository"));
    let nonce = state.snapshot.nonce.wrapping_add(1).max(1);
    state.snapshot = PageSnapshot::from((&request, nonce));

    assert_eq!(state.snapshot.nonce, 8);
}

#[test]
fn workspace_reset_is_already_loading_before_repository_summary_arrives() {
    let mut state = GitState::default();
    let mut revision = GitRepositoryLoadRevision::default();
    let _ = RepositoryReset::from((&mut state, &mut revision, "/tmp/repository".to_string()));

    assert!(RepositoryLoadingAt::from((&state, "/tmp/repository")).0);
}

#[test]
fn workspace_reset_does_not_coalesce_the_first_repository_request() {
    let mut state = GitState::default();
    let mut revision = GitRepositoryLoadRevision::default();
    let _ = RepositoryReset::from((&mut state, &mut revision, "/tmp/repository".to_string()));
    let request = RepositoryRequest::from((Entity::PLACEHOLDER, "/tmp/repository"));

    assert!(!RepositoryLoadingRequest::from((&state, &request)).0);
}

#[test]
fn cached_repository_keeps_the_page_renderable_while_refreshing() {
    let request = RepositoryRequest::from((Entity::PLACEHOLDER, "/tmp/repository"));
    let mut state = GitState::default();
    let nonce = state.snapshot.nonce.wrapping_add(1).max(1);
    state.snapshot = PageSnapshot::from((&request, nonce));
    let nonce = state.snapshot.nonce;
    let mut repository = RepositorySnapshot::from(&request);
    repository.branch = "main".to_string();

    state.snapshot.repository = Some(repository);
    state.snapshot.loading = true;
    state.snapshot.message.clear();

    assert_eq!(state.snapshot.nonce, nonce);
    assert!(state.snapshot.loading);
    assert_eq!(
        state
            .snapshot
            .repository
            .as_ref()
            .map(|repository| repository.branch.as_str()),
        Some("main")
    );
}

#[test]
fn repository_status_refresh_advances_diff_epoch_and_preserves_loaded_catalogs() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "file.txt", "content\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    let repository = RepositorySummary::try_from(SnapshotLoader(repo.path()))
        .unwrap()
        .snapshot;
    let mut state = GitState {
        snapshot: PageSnapshot {
            nonce: 7,
            repository: Some(repository),
            local_branches: CatalogProgress {
                loaded: true,
                ..Default::default()
            },
            ..Default::default()
        },
    };
    let next = RepositorySummary::try_from(SnapshotLoader(repo.path())).unwrap();

    let _ = RepositoryPatch::from((&mut state.snapshot, next.snapshot, false));

    assert_eq!(state.snapshot.nonce, 8);
    assert!(state.snapshot.local_branches.loaded);
}

#[test]
fn repository_ref_refresh_preserves_initialized_catalogs() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "file.txt", "content\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    let repository = RepositorySummary::try_from(SnapshotLoader(repo.path()))
        .unwrap()
        .snapshot;
    let mut state = GitState {
        snapshot: PageSnapshot {
            repository: Some(repository),
            local_branches: CatalogProgress {
                initialized: true,
                loaded: true,
                ..Default::default()
            },
            ..Default::default()
        },
    };
    let next = RepositorySummary::try_from(SnapshotLoader(repo.path())).unwrap();

    let _ = RepositoryPatch::from((&mut state.snapshot, next.snapshot, true));

    assert!(!state.snapshot.local_branches.loaded);
    assert!(state.snapshot.local_branches.initialized);
}
