use std::path::PathBuf;

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::UiEvent;

use crate::event::{DiffKind, DiffNextRequest, GitDiffViewport};
use crate::host::job::{BranchFilesJob, DiffJob, DiffScope, DiffScopeKind, GitForegroundRead};
use crate::host::job_runner::GitJob;
use crate::host::repository::{Repository, test_repo};
use crate::host::runtime::Runtime;
use crate::host::state::{GitDiffRevealRanges, GitState};
use crate::state::{PageControllerState, Panel, RepositoryUiState};

use super::super::DiffPlugin;
use super::super::branch_files::GitBranchFilesQuery;
use super::super::requests::{GitDiffQuery, GitDiffTarget, PendingGitDiff, PrefetchBudget};
use super::BranchReads;

#[test]
fn a_new_diff_request_replaces_the_queued_request() {
    let repo = tempfile::tempdir().unwrap();
    let target = GitDiffTarget {
        repo_root: repo.path().to_path_buf(),
        path: PathBuf::new(),
        path_bytes: Vec::new(),
        scope: DiffScope {
            kind: DiffScopeKind::Branch,
            reference: "feature".into(),
        },
    };
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiStatePlugin::<RepositoryUiState>::default(),
        DiffPlugin,
    ));
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    diff_viewport: Some(GitDiffViewport {
                        generation: 1,
                        revision: 1,
                        first_line: 0,
                        total_lines: 1,
                        has_more: false,
                        lines: vec![BranchReads::line(DiffKind::Context, 1)],
                        markers: Vec::new(),
                        error: String::new(),
                    }),
                    diff_rows: vec![crate::event::GitDiffRow::Line(0)],
                    ..Default::default()
                },
            },
            PendingGitDiff {
                target: target.clone(),
                file: None,
                page_revision: Some(2),
            },
        ))
        .id();
    let queued = app
        .world_mut()
        .spawn((
            GitJob { webview: page },
            Repository(repo.path().to_path_buf()),
            DiffJob {
                path: PathBuf::new(),
                scope: target.scope,
                branch_paths: Vec::new(),
                cached_source: None,
                branch_source: PathBuf::new(),
                branch_merge_base: String::new(),
                branch_top_line: 0,
                branch_has_more: false,
                generation: 1,
                top_line: 0,
                rows: PrefetchBudget::WINDOW_ROWS,
                content: None,
            },
        ))
        .id();

    app.update();

    assert!(!app.world().entities().contains(queued));
    let state = app.world().get::<GitState>(page).unwrap();
    assert!(state.snapshot.diff_viewport.is_none());
    assert!(state.snapshot.diff_rows.is_empty());
    let mut jobs = app
        .world_mut()
        .query_filtered::<&DiffJob, With<GitForegroundRead>>();
    assert_eq!(jobs.iter(app.world()).count(), 1);
}

#[test]
fn branch_change_clears_and_cancels_the_previous_diff_before_files_are_ready() {
    let repo = test_repo::init();
    let repo_root = repo.path().to_path_buf();
    let request = crate::event::RepositoryRequest::from(repo.path().to_string_lossy().into_owned());
    let mut repository = crate::event::RepositorySnapshot::from(&request);
    repository.repo_root = repo.path().to_string_lossy().into_owned();
    repository.path.clone_from(&repository.repo_root);
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiStatePlugin::<RepositoryUiState>::default(),
        DiffPlugin,
    ))
    .init_resource::<Runtime>();
    let page = app
        .world_mut()
        .spawn((
            vmux_ecs::PageMetadata {
                url: crate::BuiltRoute::from((crate::RouteCodec::default(), repo.path()))
                    .0
                    .unwrap(),
                ..Default::default()
            },
            GitState {
                snapshot: crate::state::PageSnapshot {
                    workspace: repository.repo_root.clone(),
                    repository: Some(repository),
                    diff_viewport: Some(GitDiffViewport {
                        generation: 1,
                        revision: 1,
                        first_line: 0,
                        total_lines: 1,
                        has_more: false,
                        lines: vec![BranchReads::line(DiffKind::Context, 1)],
                        markers: Vec::new(),
                        error: String::new(),
                    }),
                    diff_rows: vec![crate::event::GitDiffRow::Line(0)],
                    nonce: 1,
                    ..Default::default()
                },
            },
            PageControllerState {
                focused_panel: Panel::Branches,
                selected_branch: "new".to_string(),
                ..Default::default()
            },
            GitDiffRevealRanges::default(),
            GitDiffQuery {
                target: GitDiffTarget {
                    repo_root: repo_root.clone(),
                    path: PathBuf::new(),
                    path_bytes: Vec::new(),
                    scope: DiffScope {
                        kind: DiffScopeKind::Branch,
                        reference: "old".to_string(),
                    },
                },
                generation: 1,
                revision: 1,
                file: None,
                page_revision: Some(1),
                cached_source: None,
                loading: true,
            },
        ))
        .id();
    let job = app
        .world_mut()
        .spawn((
            GitJob { webview: page },
            Repository::from(repo_root),
            DiffJob {
                path: PathBuf::new(),
                scope: DiffScope {
                    kind: DiffScopeKind::Branch,
                    reference: "old".to_string(),
                },
                branch_paths: Vec::new(),
                cached_source: None,
                branch_source: PathBuf::new(),
                branch_merge_base: String::new(),
                branch_top_line: 0,
                branch_has_more: false,
                generation: 1,
                top_line: 0,
                rows: PrefetchBudget::WINDOW_ROWS,
                content: None,
            },
        ))
        .id();

    app.update();

    let state = app.world().get::<GitState>(page).unwrap();
    assert!(state.snapshot.diff_loading);
    assert!(state.snapshot.diff_viewport.is_none());
    assert!(state.snapshot.diff_rows.is_empty());
    assert!(app.world().get::<GitDiffQuery>(page).is_none());
    assert!(app.world().get_entity(job).is_err());
}

#[test]
fn repository_refresh_keeps_the_same_target_visible_until_replacement_starts() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "file.rs", "fn main() {}\n");
    let request = crate::event::RepositoryRequest::from(repo.path().to_string_lossy().into_owned());
    let mut repository = crate::event::RepositorySnapshot::from(&request);
    repository.repo_root = repo.path().to_string_lossy().into_owned();
    repository.path.clone_from(&repository.repo_root);
    let target = GitDiffTarget {
        repo_root: repo.path().to_path_buf(),
        path: file.clone(),
        path_bytes: b"file.rs".to_vec(),
        scope: DiffScope::FILE,
    };
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiStatePlugin::<RepositoryUiState>::default(),
        DiffPlugin,
    ))
    .init_resource::<Runtime>();
    let page = app
        .world_mut()
        .spawn((
            vmux_ecs::PageMetadata {
                url: crate::BuiltRoute::from((crate::RouteCodec::default(), repo.path()))
                    .0
                    .unwrap(),
                ..Default::default()
            },
            GitState {
                snapshot: crate::state::PageSnapshot {
                    workspace: repository.repo_root.clone(),
                    repository: Some(repository),
                    diff_viewport: Some(GitDiffViewport {
                        generation: 1,
                        revision: 1,
                        first_line: 0,
                        total_lines: 1,
                        has_more: false,
                        lines: vec![BranchReads::line(DiffKind::Context, 1)],
                        markers: Vec::new(),
                        error: String::new(),
                    }),
                    diff_rows: vec![crate::event::GitDiffRow::Line(0)],
                    nonce: 2,
                    ..Default::default()
                },
            },
            PageControllerState {
                focused_panel: Panel::Files,
                selected_abs_path: file.to_string_lossy().into_owned(),
                selected_path_bytes: b"file.rs".to_vec(),
                ..Default::default()
            },
            GitDiffRevealRanges::default(),
            GitDiffQuery {
                target: target.clone(),
                generation: 1,
                revision: 1,
                file: None,
                page_revision: Some(1),
                cached_source: None,
                loading: false,
            },
        ))
        .id();

    app.update();

    let state = app.world().get::<GitState>(page).unwrap();
    assert!(state.snapshot.diff_viewport.is_some());
    assert_eq!(state.snapshot.diff_rows.len(), 1);
    assert!(app.world().get::<GitDiffQuery>(page).is_some());
    let query = app.world().get::<GitDiffQuery>(page).unwrap();
    assert_eq!(query.target, target);
    assert_eq!(query.page_revision, Some(2));
}

#[test]
fn branch_files_reload_when_the_repository_revision_changes() {
    let repo = tempfile::tempdir().unwrap();
    let existing = crate::event::BranchFileEntry {
        path: "src/lib.rs".to_string(),
        path_bytes: b"src/lib.rs".to_vec(),
        previous_path: None,
        previous_path_bytes: None,
        change: crate::event::PathChange::Modified,
    };
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiStatePlugin::<RepositoryUiState>::default(),
        DiffPlugin,
    ));
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    workspace: repo.path().to_string_lossy().into_owned(),
                    nonce: 1,
                    branch_files: vec![existing.clone()],
                    branch_files_reference: "feature".to_string(),
                    branch_files_total: 1,
                    ..Default::default()
                },
            },
            PageControllerState {
                focused_panel: Panel::Branches,
                selected_branch: "feature".to_string(),
                ..Default::default()
            },
        ))
        .id();

    app.update();
    let mut foreground_jobs = app
        .world_mut()
        .query_filtered::<Entity, (With<BranchFilesJob>, With<GitForegroundRead>)>();
    assert_eq!(foreground_jobs.iter(app.world()).count(), 1);
    assert_eq!(
        app.world()
            .get::<GitBranchFilesQuery>(page)
            .map(|query| (query.generation, query.page_revision)),
        Some((1, 1))
    );
    assert_eq!(
        app.world()
            .get::<GitState>(page)
            .unwrap()
            .snapshot
            .branch_files,
        vec![existing.clone()]
    );

    app.world_mut()
        .get_mut::<GitState>(page)
        .unwrap()
        .snapshot
        .nonce = 2;
    app.update();

    assert_eq!(
        app.world()
            .get::<GitBranchFilesQuery>(page)
            .map(|query| (query.generation, query.page_revision)),
        Some((2, 2))
    );
    assert_eq!(
        app.world()
            .get::<GitState>(page)
            .unwrap()
            .snapshot
            .branch_files,
        vec![existing]
    );
    let mut foreground_jobs = app
        .world_mut()
        .query_filtered::<Entity, (With<BranchFilesJob>, With<GitForegroundRead>)>();
    assert_eq!(foreground_jobs.iter(app.world()).count(), 1);
}

#[test]
fn a_new_target_supersedes_the_previous_diff_generation() {
    for restored in [false, true] {
        for discarded in [false, true] {
            let mut app = App::new();
            app.add_plugins((
                vmux_ecs::UiIpcPlugin,
                vmux_ecs::UiStatePlugin::<RepositoryUiState>::default(),
                DiffPlugin,
            ));
            let mut entity = app
                .world_mut()
                .spawn((
                    GitState::default(),
                    PendingGitDiff {
                        target: GitDiffTarget {
                            repo_root: "/repo".into(),
                            path: "/repo/a.rs".into(),
                            path_bytes: Vec::new(),
                            scope: DiffScope::FILE,
                        },
                        file: None,
                        page_revision: None,
                    },
                ))
                .id();
            app.update();
            let previous = app.world().get::<GitDiffQuery>(entity).unwrap().generation;
            if restored {
                let cached = app.world().get::<GitDiffQuery>(entity).unwrap().clone();
                entity = app.world_mut().spawn((GitState::default(), cached)).id();
                app.update();
            }
            if discarded {
                app.world_mut().entity_mut(entity).remove::<GitDiffQuery>();
            }
            app.world_mut().entity_mut(entity).insert(PendingGitDiff {
                target: GitDiffTarget {
                    repo_root: "/repo".into(),
                    path: "/repo/b.rs".into(),
                    path_bytes: Vec::new(),
                    scope: DiffScope::FILE,
                },
                file: None,
                page_revision: None,
            });
            app.update();
            let query = app.world().get::<GitDiffQuery>(entity).unwrap();
            assert!(
                query.generation > previous,
                "restored={restored} discarded={discarded}"
            );
            assert_ne!(
                query.generation, previous,
                "restored={restored} discarded={discarded}"
            );
            assert_eq!(query.target.path, PathBuf::from("/repo/b.rs"));
        }
    }
}

#[test]
fn restored_viewport_generation_is_not_reused_by_a_fresh_query() {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiStatePlugin::<RepositoryUiState>::default(),
        DiffPlugin,
    ));
    let entity = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    diff_viewport: Some(GitDiffViewport {
                        generation: 7,
                        revision: 3,
                        first_line: 0,
                        total_lines: 0,
                        has_more: false,
                        lines: Vec::new(),
                        markers: Vec::new(),
                        error: String::new(),
                    }),
                    ..Default::default()
                },
            },
            PendingGitDiff {
                target: GitDiffTarget {
                    repo_root: "/repo".into(),
                    path: "/repo/a.rs".into(),
                    path_bytes: Vec::new(),
                    scope: DiffScope::FILE,
                },
                file: None,
                page_revision: None,
            },
        ))
        .id();

    app.update();

    assert!(
        app.world()
            .get::<GitDiffQuery>(entity)
            .is_some_and(|query| query.generation == 8)
    );
}

#[test]
fn stale_next_request_cannot_prefetch_a_replaced_diff() {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiStatePlugin::<RepositoryUiState>::default(),
        DiffPlugin,
    ));
    let page = app
        .world_mut()
        .spawn((
            GitState {
                snapshot: crate::state::PageSnapshot {
                    diff_viewport: Some(GitDiffViewport {
                        generation: 2,
                        revision: 4,
                        first_line: 0,
                        total_lines: 1000,
                        has_more: true,
                        lines: vec![BranchReads::line(DiffKind::Context, 1)],
                        markers: Vec::new(),
                        error: String::new(),
                    }),
                    ..Default::default()
                },
            },
            GitDiffQuery::for_test(2),
        ))
        .id();

    app.world_mut().trigger(UiEvent {
        page,
        payload: DiffNextRequest {
            generation: 1,
            revision: 4,
        },
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<DiffJob>>()
            .iter(app.world())
            .count(),
        0
    );

    app.world_mut().trigger(UiEvent {
        page,
        payload: DiffNextRequest {
            generation: 2,
            revision: 4,
        },
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<DiffJob>>()
            .iter(app.world())
            .count(),
        1
    );
}
