use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::UiEvent;
use vmux_query::{
    FetchNextPage, InfiniteInFlight, InfinitePageOutput, InfinitePages, InfiniteQueryKey,
    InfiniteQueryPlugin, InfiniteQuerySubscription, QueryPhase, QueryRuntimePlugin,
};

use vmux_git::event::{
    GitCatalog, GitCatalogNextRequest, GitCatalogRetryRequest, GitCommitEntry,
    GitRepositorySnapshot,
};
use vmux_git::state::{
    GitBranchFilesPatch, GitCatalogProgress, GitPageControllerState, GitPageSnapshot, GitPanel,
    GitUiState,
};
use vmux_git::{GitCatalogRevision, GitState};

use super::project::CatalogProjectionPlugin;
use super::requests::CatalogRequestsPlugin;
use super::sync::{AUTO_COMMIT_LIMIT, CatalogSyncPlugin};
use super::{
    CATALOG_POLICY, CatalogContext, CatalogPlugin, CommitsCatalog, GitCatalogKey,
    LocalBranchesCatalog,
};

fn repository_at(path: &str) -> GitRepositorySnapshot {
    GitRepositorySnapshot {
        path: path.to_string(),
        repo_root: path.to_string(),
        repo_name: "repository".to_string(),
        is_worktree: false,
        branch: "main".to_string(),
        base_ref: String::new(),
        upstream: String::new(),
        ahead: 0,
        behind: 0,
        files: Vec::new(),
        commits: Vec::new(),
        branches: Vec::new(),
        remote_branches: Vec::new(),
        tags: Vec::new(),
        stashes: Vec::new(),
    }
}

fn commit(index: usize) -> GitCommitEntry {
    let sha = format!("{index:040x}");
    GitCommitEntry {
        short_sha: sha.get(..7).unwrap_or(&sha).to_string(),
        sha,
        author: "dev".to_string(),
        date: "now".to_string(),
        summary: format!("commit {index}"),
        body: String::new(),
        references: String::new(),
    }
}

fn catalog_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_job::JobsPlugin,
        vmux_ecs::UiStatePlugin::<GitUiState>::default(),
        CatalogPlugin,
    ));
    app.finish();
    app.cleanup();
    app
}

fn drive_until(app: &mut App, mut done: impl FnMut(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        app.update();
        if done(app) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for catalog query");
}

#[test]
fn commit_message_edits_do_not_retry_failed_catalogs() {
    let mut app = catalog_app();
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: GitPageSnapshot {
                    repository: Some(repository_at("/tmp/repository")),
                    local_branches: GitCatalogProgress {
                        loaded: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
            GitPageControllerState {
                focused_panel: GitPanel::Files,
                ..Default::default()
            },
        ))
        .id();
    app.update();

    app.world_mut()
        .get_mut::<GitState>(page)
        .expect("git state")
        .snapshot = GitPageSnapshot {
        repository: Some(repository_at("/tmp/repository")),
        local_branches: GitCatalogProgress {
            loaded: true,
            ..Default::default()
        },
        commits: GitCatalogProgress {
            failed: true,
            ..Default::default()
        },
        message: "catalog failed".to_string(),
        ..Default::default()
    };
    app.world_mut()
        .get_mut::<GitPageControllerState>(page)
        .expect("controller")
        .commit_message = "message".to_string();
    app.update();

    assert!(
        app.world()
            .get::<GitState>(page)
            .expect("git state")
            .snapshot
            .commits
            .failed
    );
    assert_eq!(
        app.world()
            .get::<GitState>(page)
            .expect("git state")
            .snapshot
            .message,
        "catalog failed"
    );

    app.world_mut()
        .get_mut::<GitPageControllerState>(page)
        .expect("controller")
        .focused_panel = GitPanel::Commits;
    app.update();

    let progress = app
        .world()
        .get::<GitState>(page)
        .expect("git state")
        .snapshot
        .commits;
    assert!(!progress.failed);
    assert!(progress.loading);
    assert!(
        app.world()
            .get::<GitState>(page)
            .expect("git state")
            .snapshot
            .message
            .is_empty()
    );
}

#[test]
fn automatic_commit_lookup_stops_at_the_bounded_limit() {
    let mut app = catalog_app();
    let mut repository = repository_at("/tmp/repository");
    repository.commits = (0..AUTO_COMMIT_LIMIT).map(commit).collect();
    let controller = GitPageControllerState {
        selected_commit: "f".repeat(40),
        focused_panel: GitPanel::Commits,
        ..Default::default()
    };
    let key = GitCatalogKey {
        repo_root: PathBuf::from("/tmp/repository"),
        current_branch: "main".to_string(),
        epoch: 1,
    };
    app.world_mut().spawn((
        vmux_ecs::Active,
        InfiniteQueryKey::<CommitsCatalog, GitCatalogKey> {
            key: key.clone(),
            marker: PhantomData,
        },
        InfinitePages::<CommitsCatalog, Vec<GitCommitEntry>, usize> {
            pages: vec![repository.commits.clone()],
            page_cursors: vec![(None, Some(AUTO_COMMIT_LIMIT))],
            next_cursor: Some(AUTO_COMMIT_LIMIT),
            has_next: true,
            fetched_at_ms: Some(i64::MAX / 2),
            revision: 1,
            ..Default::default()
        },
        QueryPhase::Ready,
        CATALOG_POLICY,
        vmux_query::QueryTags::default(),
    ));
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: GitPageSnapshot {
                    repository: Some(repository),
                    local_branches: GitCatalogProgress {
                        loaded: true,
                        ..Default::default()
                    },
                    commits: GitCatalogProgress {
                        loaded: true,
                        has_more: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
            controller.clone(),
            CatalogContext::from(&controller),
            InfiniteQuerySubscription::<CommitsCatalog, GitCatalogKey> {
                key,
                force: false,
                policy: Some(CATALOG_POLICY),
                max_pages: None,
                tags: Vec::new(),
                marker: PhantomData,
            },
        ))
        .id();

    app.update();

    let state = app.world().get::<GitState>(page).expect("git state");
    assert!(!state.snapshot.commits.loading);
    assert!(
        app.world()
            .resource::<Messages<FetchNextPage<CommitsCatalog, GitCatalogKey>>>()
            .is_empty()
    );
}

#[test]
fn catalog_revision_continues_automatic_commit_lookup() {
    let mut app = catalog_app();
    let mut repository = repository_at("/tmp/repository");
    repository.commits.push(commit(0));
    let controller = GitPageControllerState {
        selected_commit: "f".repeat(40),
        focused_panel: GitPanel::Commits,
        ..Default::default()
    };
    let key = GitCatalogKey {
        repo_root: PathBuf::from("/tmp/repository"),
        current_branch: "main".to_string(),
        epoch: 1,
    };
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: GitPageSnapshot {
                    repository: Some(repository),
                    local_branches: GitCatalogProgress {
                        loaded: true,
                        ..Default::default()
                    },
                    commits: GitCatalogProgress {
                        loaded: true,
                        loading: true,
                        has_more: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
            controller.clone(),
            CatalogContext::from(&controller),
            InfiniteQuerySubscription::<CommitsCatalog, GitCatalogKey> {
                key: key.clone(),
                force: false,
                policy: Some(CATALOG_POLICY),
                max_pages: None,
                tags: Vec::new(),
                marker: PhantomData,
            },
        ))
        .id();
    app.update();
    assert!(
        app.world()
            .resource::<Messages<FetchNextPage<CommitsCatalog, GitCatalogKey>>>()
            .is_empty()
    );

    app.world_mut()
        .get_mut::<GitState>(page)
        .expect("git state")
        .bypass_change_detection()
        .snapshot
        .commits
        .loading = false;
    let mut revision = app
        .world_mut()
        .get_mut::<GitCatalogRevision>(page)
        .expect("catalog revision");
    revision.sequence = revision.sequence.wrapping_add(1).max(1);
    app.update();

    let state = app.world().get::<GitState>(page).expect("git state");
    assert!(state.snapshot.commits.loading);
}

#[test]
fn branch_files_load_before_branch_catalogs() {
    let mut app = catalog_app();
    let controller = GitPageControllerState {
        selected_branch: "feature".to_string(),
        focused_panel: GitPanel::Branches,
        ..Default::default()
    };
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: GitPageSnapshot {
                    repository: Some(repository_at("/tmp/repository")),
                    ..Default::default()
                },
            },
            controller.clone(),
            CatalogContext::from(&controller),
        ))
        .id();

    app.update();

    assert!(
        app.world()
            .get::<InfiniteQuerySubscription<LocalBranchesCatalog, GitCatalogKey>>(page)
            .is_none()
    );

    let patch = GitBranchFilesPatch {
        reference: "feature".to_string(),
        base_ref: Some("main".to_string()),
        diff_paths: Some(Vec::new()),
        page: None,
        diff_loading: Some(false),
        loading: false,
        error: String::new(),
    };
    patch.apply_to(
        &mut app
            .world_mut()
            .get_mut::<GitState>(page)
            .expect("git state")
            .bypass_change_detection()
            .snapshot,
    );
    let mut revision = app
        .world_mut()
        .get_mut::<GitCatalogRevision>(page)
        .expect("catalog revision");
    revision.sequence = revision.sequence.wrapping_add(1).max(1);
    app.update();

    assert!(
        app.world()
            .get::<InfiniteQuerySubscription<LocalBranchesCatalog, GitCatalogKey>>(page)
            .is_some()
    );
}

static FLAKY_FAIL_SECOND_PAGE: AtomicBool = AtomicBool::new(true);
static FLAKY_CALLS: AtomicUsize = AtomicUsize::new(0);

fn fetch_flaky_commits(
    _key: GitCatalogKey,
    cursor: Option<usize>,
) -> Result<InfinitePageOutput<Vec<GitCommitEntry>, usize>, String> {
    FLAKY_CALLS.fetch_add(1, Ordering::SeqCst);
    let offset = cursor.unwrap_or(0);
    if offset == 40 && FLAKY_FAIL_SECOND_PAGE.swap(false, Ordering::SeqCst) {
        return Err("simulated page 2 failure".to_string());
    }
    let page = (offset..offset + 40).map(commit).collect::<Vec<_>>();
    let next_cursor = (offset + 40 < 120).then_some(offset + 40);
    Ok(InfinitePageOutput {
        page,
        next_cursor,
        prev_cursor: (offset > 0).then_some(offset.saturating_sub(40)),
        total_hint: Some(120),
    })
}

fn custom_commit_app(
    fetcher: vmux_query::InfinitePageFetchFn<GitCatalogKey, usize, Vec<GitCommitEntry>, String>,
) -> App {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_job::JobsPlugin,
        vmux_ecs::UiStatePlugin::<GitUiState>::default(),
        QueryRuntimePlugin,
        InfiniteQueryPlugin::<
            LocalBranchesCatalog,
            GitCatalogKey,
            usize,
            Vec<vmux_git::event::GitBranchEntry>,
        >::new(|_, _| Ok(InfinitePageOutput::default()))
        .with_policy(CATALOG_POLICY),
        InfiniteQueryPlugin::<
            super::RemoteBranchesCatalog,
            GitCatalogKey,
            usize,
            Vec<vmux_git::event::GitBranchEntry>,
        >::new(|_, _| Ok(InfinitePageOutput::default()))
        .with_policy(CATALOG_POLICY),
        InfiniteQueryPlugin::<
            super::TagsCatalog,
            GitCatalogKey,
            usize,
            Vec<vmux_git::event::GitTagEntry>,
        >::new(|_, _| Ok(InfinitePageOutput::default()))
        .with_policy(CATALOG_POLICY),
        InfiniteQueryPlugin::<CommitsCatalog, GitCatalogKey, usize, Vec<GitCommitEntry>>::new(
            fetcher,
        )
        .with_policy(CATALOG_POLICY),
        InfiniteQueryPlugin::<
            super::StashesCatalog,
            GitCatalogKey,
            usize,
            Vec<vmux_git::event::GitStashEntry>,
        >::new(|_, _| Ok(InfinitePageOutput::default()))
        .with_policy(CATALOG_POLICY),
        CatalogRequestsPlugin,
        CatalogSyncPlugin,
        CatalogProjectionPlugin,
    ));
    app.finish();
    app.cleanup();
    app
}

#[test]
fn inline_retry_recovers_failed_page_without_dropping_loaded_commits() {
    FLAKY_FAIL_SECOND_PAGE.store(true, Ordering::SeqCst);
    FLAKY_CALLS.store(0, Ordering::SeqCst);
    let mut app = custom_commit_app(fetch_flaky_commits);
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: GitPageSnapshot {
                    repository: Some(repository_at("/tmp/flaky")),
                    local_branches: GitCatalogProgress {
                        loaded: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
            GitPageControllerState {
                focused_panel: GitPanel::Commits,
                ..Default::default()
            },
        ))
        .id();

    drive_until(&mut app, |app| {
        let state = app.world().get::<GitState>(page).expect("state");
        state.snapshot.commits.loaded && !state.snapshot.commits.loading
    });
    let state = app.world().get::<GitState>(page).expect("state");
    assert_eq!(
        state
            .snapshot
            .repository
            .as_ref()
            .expect("repo")
            .commits
            .len(),
        40
    );
    assert!(state.snapshot.commits.has_more);

    app.world_mut().trigger(UiEvent {
        page,
        payload: GitCatalogNextRequest {
            catalog: GitCatalog::Commits,
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: GitCatalogNextRequest {
            catalog: GitCatalog::Commits,
        },
    });
    drive_until(&mut app, |app| {
        app.world()
            .get::<GitState>(page)
            .expect("state")
            .snapshot
            .commits
            .failed
    });
    let state = app.world().get::<GitState>(page).expect("state");
    assert_eq!(
        state
            .snapshot
            .repository
            .as_ref()
            .expect("repo")
            .commits
            .len(),
        40
    );
    assert!(state.snapshot.commits.has_more);
    assert_eq!(state.snapshot.message, "simulated page 2 failure");
    assert_eq!(FLAKY_CALLS.load(Ordering::SeqCst), 2);

    app.world_mut().trigger(UiEvent {
        page,
        payload: GitCatalogRetryRequest {
            catalog: GitCatalog::Commits,
        },
    });
    drive_until(&mut app, |app| {
        let state = app.world().get::<GitState>(page).expect("state");
        state
            .snapshot
            .repository
            .as_ref()
            .expect("repo")
            .commits
            .len()
            == 80
            && !state.snapshot.commits.loading
    });
    let state = app.world().get::<GitState>(page).expect("state");
    assert!(!state.snapshot.commits.failed);
    assert!(state.snapshot.commits.has_more);
    assert!(state.snapshot.message.is_empty());
}

static SLOW_GATE: AtomicBool = AtomicBool::new(true);

fn fetch_gated_commits(
    key: GitCatalogKey,
    cursor: Option<usize>,
) -> Result<InfinitePageOutput<Vec<GitCommitEntry>, usize>, String> {
    let offset = cursor.unwrap_or(0);
    if key.repo_root == std::path::Path::new("/tmp/slow-repo") {
        let deadline = Instant::now() + Duration::from_secs(2);
        while SLOW_GATE.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        return Ok(InfinitePageOutput {
            page: vec![commit(900 + offset)],
            next_cursor: None,
            prev_cursor: None,
            total_hint: Some(1),
        });
    }
    Ok(InfinitePageOutput {
        page: vec![commit(1 + offset)],
        next_cursor: None,
        prev_cursor: None,
        total_hint: Some(1),
    })
}

#[test]
fn switching_repository_cancels_in_flight_catalog_page_and_projects_new_key() {
    SLOW_GATE.store(true, Ordering::SeqCst);
    let mut app = custom_commit_app(fetch_gated_commits);
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: GitPageSnapshot {
                    repository: Some(repository_at("/tmp/slow-repo")),
                    local_branches: GitCatalogProgress {
                        loaded: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
            GitPageControllerState {
                focused_panel: GitPanel::Commits,
                ..Default::default()
            },
        ))
        .id();

    app.update();
    app.update();
    let in_flight_count = app
        .world_mut()
        .query_filtered::<&InfiniteQueryKey<CommitsCatalog, GitCatalogKey>, With<InfiniteInFlight>>(
        )
        .iter(app.world())
        .count();
    assert_eq!(in_flight_count, 1);

    {
        let mut state = app.world_mut().get_mut::<GitState>(page).expect("state");
        state.snapshot.repository = Some(repository_at("/tmp/fast-repo"));
        state.snapshot.commits = GitCatalogProgress::default();
    }
    app.update();

    let slow_still_in_flight = app
        .world_mut()
        .query_filtered::<&InfiniteQueryKey<CommitsCatalog, GitCatalogKey>, With<InfiniteInFlight>>(
        )
        .iter(app.world())
        .any(|k| k.key.repo_root == std::path::Path::new("/tmp/slow-repo"));
    assert!(!slow_still_in_flight);

    SLOW_GATE.store(false, Ordering::SeqCst);
    drive_until(&mut app, |app| {
        let state = app.world().get::<GitState>(page).expect("state");
        state.snapshot.commits.loaded && !state.snapshot.commits.loading
    });

    let commits = &app
        .world()
        .get::<GitState>(page)
        .expect("state")
        .snapshot
        .repository
        .as_ref()
        .expect("repo")
        .commits;
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].summary, "commit 1");
}

fn init_git_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    run_git(dir.path(), &["init", "-b", "main"]);
    run_git(dir.path(), &["config", "user.name", "Vmux Test"]);
    run_git(dir.path(), &["config", "user.email", "test@vmux.ai"]);
    dir
}

fn run_git(dir: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Vmux Test")
        .env("GIT_AUTHOR_EMAIL", "test@vmux.ai")
        .env("GIT_COMMITTER_NAME", "Vmux Test")
        .env("GIT_COMMITTER_EMAIL", "test@vmux.ai")
        .status()
        .expect("git command");
    assert!(status.success(), "git {:?} failed", args);
}

#[test]
fn real_git_repository_paginates_commits_via_infinite_query() {
    let repo = init_git_repo();
    for index in 0..45 {
        let name = format!("f-{index}.txt");
        std::fs::write(repo.path().join(&name), format!("v{index}\n")).expect("write");
        run_git(repo.path(), &["add", &name]);
        run_git(repo.path(), &["commit", "-qm", &format!("commit-{index}")]);
    }
    let root = repo.path().to_string_lossy().into_owned();
    let mut app = catalog_app();
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: GitPageSnapshot {
                    workspace: root.clone(),
                    repository: Some(repository_at(&root)),
                    ..Default::default()
                },
            },
            GitPageControllerState {
                focused_panel: GitPanel::Commits,
                ..Default::default()
            },
        ))
        .id();

    drive_until(&mut app, |app| {
        let state = app.world().get::<GitState>(page).expect("state");
        state.snapshot.commits.loaded
            && !state.snapshot.commits.loading
            && state.snapshot.local_branches.loaded
    });
    let state = app.world().get::<GitState>(page).expect("state");
    assert_eq!(
        state
            .snapshot
            .repository
            .as_ref()
            .expect("repo")
            .commits
            .len(),
        40
    );
    assert!(state.snapshot.commits.has_more);

    app.world_mut().trigger(UiEvent {
        page,
        payload: GitCatalogNextRequest {
            catalog: GitCatalog::Commits,
        },
    });
    drive_until(&mut app, |app| {
        let state = app.world().get::<GitState>(page).expect("state");
        state
            .snapshot
            .repository
            .as_ref()
            .expect("repo")
            .commits
            .len()
            == 45
            && !state.snapshot.commits.loading
    });
    let state = app.world().get::<GitState>(page).expect("state");
    assert!(!state.snapshot.commits.has_more);
    let pages_ready = app
        .world_mut()
        .query::<(
            &QueryPhase,
            &InfinitePages<CommitsCatalog, Vec<GitCommitEntry>, usize>,
        )>()
        .iter(app.world())
        .any(|(phase, pages)| *phase == QueryPhase::Ready && pages.pages.len() == 2);
    assert!(pages_ready);
}
