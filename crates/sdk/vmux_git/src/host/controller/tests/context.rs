use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::UiStateWrite;

use crate::event::{DirectoryOpenRequest, RepositoryRequest, RepositorySnapshot};
use crate::host::job::RepositoryJob;
use crate::host::read::SourceIdentity;
use crate::host::repository::{RepositoryQuery, test_repo};
use crate::host::runtime::Runtime;
use crate::host::state::{GitState, StatePlugin};
use crate::host::watch::{GitSubscriptionKind, GitWatch, GitWatchSubscription, SubscribedRepoRoot};
use crate::state::{PageContext, PageControllerState, Panel, RepositoryUiState, WorkspaceChanged};

use super::super::ControllerPlugin;
use super::super::context::{RepositoryProbe, RepositoryProbeTask};
use super::super::reconcile::ReconcilePlugin;

#[derive(Resource, Default)]
struct InitialRequests {
    repositories: Vec<RepositoryRequest>,
    directories: Vec<String>,
}

impl InitialRequests {
    fn settle(app: &mut App) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            app.update();
            let requests = app.world().resource::<Self>();
            if !requests.repositories.is_empty() || !requests.directories.is_empty() {
                return;
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
    }

    fn repository(trigger: On<RepositoryRequest>, mut requests: ResMut<Self>) {
        requests.repositories.push(trigger.event().clone());
    }

    fn directory(trigger: On<DirectoryOpenRequest>, mut requests: ResMut<Self>) {
        requests.directories.push(trigger.event().path.clone());
    }
}

#[test]
fn retiring_a_repository_presence_probe_retains_its_native_drain() {
    let repo = test_repo::init();
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, StatePlugin, ControllerPlugin))
        .init_resource::<InitialRequests>()
        .add_observer(InitialRequests::repository)
        .add_observer(InitialRequests::directory);
    let path = repo.path().to_string_lossy().into_owned();
    let page = app
        .world_mut()
        .spawn(GitState {
            snapshot: crate::state::PageSnapshot {
                workspace: path.clone(),
                loading: true,
                ..Default::default()
            },
        })
        .id();
    let (started_tx, started_rx) = mpsc::sync_channel(0);
    let (release_tx, release_rx) = mpsc::channel();
    let input = path.clone();
    let task = crate::GitTask::try_from((
        &app.world().resource::<Runtime>().interactive,
        None,
        move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            bool::from(RepositoryQuery(Path::new(&input)))
        },
    ))
    .ok()
    .unwrap();
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let probe = app
        .world_mut()
        .spawn((
            RepositoryProbe {
                owner: page,
                path,
                revision: 0,
                source: SourceIdentity::from(repo.path()),
            },
            RepositoryProbeTask(task),
        ))
        .id();
    app.world_mut().entity_mut(page).remove::<GitState>();
    app.update();
    assert!(app.world().get_entity(probe).is_ok());
    release_tx.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get_entity(probe).is_ok() {
        app.update();
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    let requests = app.world().resource::<InitialRequests>();
    assert!(requests.repositories.is_empty());
    assert!(requests.directories.is_empty());
}

#[test]
fn context_received_before_page_state_is_replayed_after_initialization() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, ControllerPlugin));
    let webview = app.world_mut().spawn_empty().id();

    app.world_mut()
        .trigger(UiStateWrite::<RepositoryUiState>::from_event(
            webview,
            &PageContext {
                working_directory: "/tmp/repository".to_string(),
                page_url: String::new(),
            },
        ));
    app.update();

    let state = app.world().get::<GitState>(webview).unwrap();
    assert_eq!(state.snapshot.workspace, "/tmp/repository");
}

#[test]
fn bare_git_page_opens_repository_from_working_directory() {
    let repository = tempfile::tempdir().unwrap();
    fs::create_dir(repository.path().join(".git")).unwrap();
    let path = repository.path().to_string_lossy().into_owned();
    let commit = "a".repeat(40);
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, ControllerPlugin))
        .init_resource::<InitialRequests>()
        .add_observer(InitialRequests::repository)
        .add_observer(InitialRequests::directory);
    let webview = app.world_mut().spawn_empty().id();

    app.world_mut()
        .trigger(UiStateWrite::<RepositoryUiState>::from_event(
            webview,
            &PageContext {
                working_directory: path.clone(),
                page_url: format!("repo://?commit={commit}"),
            },
        ));
    InitialRequests::settle(&mut app);

    let requests = app.world().resource::<InitialRequests>();
    assert_eq!(requests.repositories.len(), 1);
    assert_eq!(requests.repositories[0].path, path);
    assert_eq!(requests.repositories[0].commit, commit);
    assert!(requests.directories.is_empty());
}

#[test]
fn bare_git_page_opens_directory_when_working_directory_is_not_a_repository() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().to_string_lossy().into_owned();
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, ControllerPlugin))
        .init_resource::<InitialRequests>()
        .add_observer(InitialRequests::repository)
        .add_observer(InitialRequests::directory);
    let webview = app.world_mut().spawn_empty().id();

    app.world_mut()
        .trigger(UiStateWrite::<RepositoryUiState>::from_event(
            webview,
            &PageContext {
                working_directory: path.clone(),
                page_url: "repo://".to_string(),
            },
        ));
    InitialRequests::settle(&mut app);

    let requests = app.world().resource::<InitialRequests>();
    assert!(requests.repositories.is_empty());
    assert_eq!(requests.directories, vec![path]);
}

#[test]
fn matching_workspace_update_does_not_supersede_an_explicit_repository_load() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, ControllerPlugin));
    let request = RepositoryRequest {
        page: Entity::PLACEHOLDER,
        path: "/tmp/repository/project".into(),
        label: "project".into(),
        branch: "main".into(),
        commit: String::new(),
        request_id: 7,
    };
    let webview = app
        .world_mut()
        .spawn(GitState {
            snapshot: crate::state::PageSnapshot::from((&request, 1)),
        })
        .id();

    app.world_mut()
        .trigger(UiStateWrite::<RepositoryUiState>::from_event(
            webview,
            &WorkspaceChanged {
                path: "/tmp/repository/./project".into(),
                branch: "main".into(),
                error: String::new(),
            },
        ));
    app.update();

    let state = app.world().get::<GitState>(webview).unwrap();
    assert_eq!(state.snapshot.workspace, "/tmp/repository/project");
    assert_eq!(state.snapshot.repository_request_id, 7);
    assert!(state.snapshot.loading);
}

#[test]
fn different_workspace_update_supersedes_an_explicit_repository_load() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, ControllerPlugin));
    let request = RepositoryRequest {
        page: Entity::PLACEHOLDER,
        path: "/tmp/repository/project".into(),
        label: "project".into(),
        branch: "main".into(),
        commit: String::new(),
        request_id: 7,
    };
    let webview = app
        .world_mut()
        .spawn(GitState {
            snapshot: crate::state::PageSnapshot::from((&request, 1)),
        })
        .id();

    app.world_mut()
        .trigger(UiStateWrite::<RepositoryUiState>::from_event(
            webview,
            &WorkspaceChanged {
                path: "/tmp/other".into(),
                branch: "other".into(),
                error: String::new(),
            },
        ));
    app.update();

    let state = app.world().get::<GitState>(webview).unwrap();
    assert_eq!(state.snapshot.workspace, "/tmp/other");
    assert_eq!(state.snapshot.repository_request_id, 0);
    assert!(state.snapshot.loading);
}

#[test]
fn cache_restore_does_not_skip_a_workspace_update_in_the_same_patch() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, StatePlugin, ControllerPlugin));
    let request = RepositoryRequest::from((Entity::PLACEHOLDER, "/tmp/cached"));
    let source = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    workspace: "/tmp/cached".to_string(),
                    repository: Some(RepositorySnapshot {
                        path: "/tmp/cached".to_string(),
                        repo_root: "/tmp/cached".to_string(),
                        repo_name: "cached".to_string(),
                        branch: "main".to_string(),
                        ..RepositorySnapshot::from(&request)
                    }),
                    loading: false,
                    ..Default::default()
                },
            },
            PageControllerState {
                selected_branch: "main".to_string(),
                ..Default::default()
            },
        ))
        .id();
    app.world_mut().entity_mut(source).remove::<GitState>();
    let target = app.world_mut().spawn(GitState::default()).id();

    app.world_mut()
        .trigger(UiStateWrite::<RepositoryUiState>::from_event(
            target,
            &crate::state::RepositoryUiStatePatch {
                context: Some(PageContext {
                    working_directory: "/tmp/cached".to_string(),
                    page_url: String::new(),
                }),
                workspace: Some(WorkspaceChanged {
                    path: "/tmp/other".to_string(),
                    branch: "other".to_string(),
                    error: String::new(),
                }),
                ..Default::default()
            },
        ));
    app.update();

    let state = app.world().get::<GitState>(target).unwrap();
    assert_eq!(state.snapshot.workspace, "/tmp/other");
    assert!(state.snapshot.loading);
    assert_eq!(
        app.world()
            .get::<PageControllerState>(target)
            .unwrap()
            .selected_branch,
        "other"
    );
}

#[test]
fn cached_repository_keeps_the_checkout_when_a_legacy_url_names_another_branch() {
    for branch in ["main", "feature/ui"] {
        let mut app = App::new();
        app.add_plugins((vmux_ecs::UiIpcPlugin, StatePlugin, ControllerPlugin));
        let path = "/tmp/cached";
        let request = RepositoryRequest::from((Entity::PLACEHOLDER, path));
        let mut controller = PageControllerState {
            selected_branch: "main".into(),
            ..Default::default()
        };
        controller.focused_panel = Panel::Branches;
        let source = app
            .world_mut()
            .spawn((
                GitState {
                    snapshot: crate::state::PageSnapshot {
                        workspace: path.into(),
                        repository: Some(RepositorySnapshot {
                            path: path.into(),
                            repo_root: path.into(),
                            branch: "main".into(),
                            ..RepositorySnapshot::from(&request)
                        }),
                        branch_files_reference: "main".into(),
                        branch_diff_paths: vec!["old.txt".into()],
                        loading: false,
                        ..Default::default()
                    },
                },
                controller,
            ))
            .id();
        app.world_mut().entity_mut(source).remove::<GitState>();
        app.world_mut().flush();
        let target = app.world_mut().spawn(GitState::default()).id();
        let url = crate::BuiltRoute::from((
            crate::RouteCodec::default(),
            Path::new("/tmp/cached"),
            Panel::Branches,
            Some(branch),
        ))
        .0
        .unwrap();
        app.world_mut()
            .trigger(UiStateWrite::<RepositoryUiState>::from_event(
                target,
                &PageContext {
                    working_directory: path.into(),
                    page_url: url.to_string(),
                },
            ));

        app.world_mut().flush();
        let restored = app.world().get::<PageControllerState>(target).unwrap();
        assert_eq!(restored.focused_panel, Panel::Branches);
        assert_eq!(restored.selected_branch, "main");
        let state = app.world().get::<GitState>(target).unwrap();
        assert_eq!(state.snapshot.branch_diff_paths, ["old.txt"]);
    }
}

#[test]
fn navigation_context_restores_each_git_view_including_back_to_changes() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, ControllerPlugin));
    let path = "/tmp/repository";
    let request = RepositoryRequest::from((Entity::PLACEHOLDER, path));
    let webview = app
        .world_mut()
        .spawn(GitState {
            snapshot: crate::state::PageSnapshot {
                workspace: path.into(),
                repository: Some(RepositorySnapshot {
                    path: path.into(),
                    repo_root: path.into(),
                    branch: "main".into(),
                    ..RepositorySnapshot::from(&request)
                }),
                loading: false,
                ..Default::default()
            },
        })
        .id();
    let commit = "a".repeat(40);
    for (panel, selection) in [
        (Panel::Branches, "feature/ui"),
        (Panel::Commits, commit.as_str()),
        (Panel::Stash, "stash@{1}"),
        (Panel::Files, ""),
    ] {
        let url = crate::BuiltRoute::from((
            crate::RouteCodec::default(),
            Path::new(path),
            panel,
            Some(selection),
        ))
        .0
        .unwrap();
        app.world_mut()
            .trigger(UiStateWrite::<RepositoryUiState>::from_event(
                webview,
                &PageContext {
                    working_directory: path.into(),
                    page_url: url,
                },
            ));
        app.update();
        let controller = app.world().get::<PageControllerState>(webview).unwrap();
        assert_eq!(controller.focused_panel, panel);
        match panel {
            Panel::Branches => assert_eq!(controller.selected_branch, "main"),
            Panel::Commits => assert_eq!(controller.selected_commit, selection),
            Panel::Stash => assert_eq!(controller.selected_stash, selection),
            Panel::Files => assert!(controller.selected_commit.is_empty()),
        }
    }
    let complete = crate::state::CatalogProgress {
        loaded: true,
        ..Default::default()
    };
    {
        let mut state = app.world_mut().get_mut::<GitState>(webview).unwrap();
        state.snapshot.local_branches = complete;
        state.snapshot.remote_branches = complete;
        state.snapshot.tags = complete;
    }
    app.update();
    assert_eq!(
        app.world()
            .get::<PageControllerState>(webview)
            .unwrap()
            .selected_branch,
        "main"
    );
}

#[test]
fn cache_restore_reuses_the_watch_and_revalidates_in_background() {
    let repo = test_repo::init();
    let path = repo.path().to_string_lossy().into_owned();
    let mut app = App::new();
    app.add_plugins((vmux_ecs::UiIpcPlugin, StatePlugin, ControllerPlugin))
        .insert_non_send(GitWatch::test());
    let request = RepositoryRequest::from((Entity::PLACEHOLDER, path.clone()));
    let source = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    workspace: path.clone(),
                    repository: Some(RepositorySnapshot {
                        path: path.clone(),
                        repo_root: path.clone(),
                        repo_name: "cached".to_string(),
                        branch: "main".to_string(),
                        ..RepositorySnapshot::from(&request)
                    }),
                    loading: false,
                    ..Default::default()
                },
            },
            PageControllerState {
                selected_branch: "main".to_string(),
                ..Default::default()
            },
        ))
        .id();
    let prepared = GitWatchSubscription::try_from(repo.path()).unwrap();
    let _ = SubscribedRepoRoot::from((
        &mut *app.world_mut().non_send_mut::<GitWatch>(),
        source,
        repo.path(),
        GitSubscriptionKind::Page,
        prepared,
    ));
    app.world_mut().entity_mut(source).remove::<GitState>();
    let target = app
        .world_mut()
        .spawn((GitState::default(), vmux_ecs::PageTransition))
        .id();

    app.world_mut()
        .trigger(UiStateWrite::<RepositoryUiState>::from_event(
            target,
            &crate::state::RepositoryUiStatePatch {
                context: Some(PageContext {
                    working_directory: path.clone(),
                    page_url: String::new(),
                }),
                ..Default::default()
            },
        ));
    app.update();

    assert!(
        app.world()
            .get::<GitState>(target)
            .unwrap()
            .snapshot
            .loading
    );
    assert!(app.world().non_send::<GitWatch>().has_subscription(target));
    let mut repository_jobs = app.world_mut().query::<&RepositoryJob>();
    let jobs = repository_jobs
        .iter(app.world())
        .map(|job| (job.path.clone(), job.refresh_catalogs, job.revision))
        .collect::<Vec<_>>();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].0, repo.path());
    assert!(jobs[0].1);
    assert!(jobs[0].2 > 0);
}

#[test]
fn repository_state_does_not_turn_a_project_page_into_git() {
    let mut app = App::new();
    app.add_plugins(ReconcilePlugin);
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    repository: Some(RepositorySnapshot {
                        path: "/tmp/repository".to_string(),
                        repo_root: "/tmp/repository".to_string(),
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
                    }),
                    ..Default::default()
                },
            },
            PageControllerState::default(),
            vmux_ecs::PageMetadata {
                url: "projects://".to_string(),
                ..Default::default()
            },
        ))
        .id();

    app.update();

    assert_eq!(
        app.world().get::<vmux_ecs::PageMetadata>(page).unwrap().url,
        "projects://"
    );
}
