use std::path::PathBuf;
use std::sync::Arc;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;

use crate::event::{
    DiffKind, DiffLine, FileStatus, GitCatalog, GitDiffViewport, GitLineMarker, GitLineStatus,
    GitOperationError, GitOperationResult, GitRepositorySnapshot,
};
use crate::host::job::{CatalogJob, DiffJob, DiffScope, RepositoryJob, StageJob};
use crate::host::repository::{GitRepository, RepositorySnapshot, test_repo};
use crate::state::GitUiState;

use super::catalog::CatalogOutput;
use super::deliver::DeliverPlugin;
use super::{
    DiffLineMarkers, DiffOutput, FailureOutput, GitJob, GitJobRunning, GitJobs, JobPhaseSet,
    JobPlugin, OperationOutput, RepositoryOutput,
};

#[derive(Resource, Default)]
struct CapturedOutputs {
    diffs: Vec<GitDiffViewport>,
    operations: Vec<OperationOutput>,
}

fn capture_outputs(
    diffs: Query<&DiffOutput>,
    operations: Query<&OperationOutput>,
    mut captured: ResMut<CapturedOutputs>,
) {
    for output in &diffs {
        captured.diffs.push(output.viewport.clone());
    }
    for output in &operations {
        captured.operations.push(output.clone());
    }
}

fn app() -> App {
    let mut app = App::new();
    app.init_resource::<CapturedOutputs>()
        .add_plugins((
            vmux_ecs::UiIpcPlugin,
            vmux_job::JobsPlugin,
            vmux_ecs::UiStatePlugin::<GitUiState>::default(),
            JobPlugin,
        ))
        .add_systems(
            Update,
            capture_outputs
                .after(JobPhaseSet::Poll)
                .before(JobPhaseSet::Deliver),
        );
    app
}

fn captured(app: &mut App) -> CapturedOutputs {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while std::time::Instant::now() < deadline {
        app.update();
        let mut captured = app.world_mut().resource_mut::<CapturedOutputs>();
        if !captured.diffs.is_empty() || !captured.operations.is_empty() {
            return std::mem::take(&mut *captured);
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("git job did not finish");
}

fn dirty_repo() -> (tempfile::TempDir, PathBuf) {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(repo.path(), "a.txt", "two\n");
    (repo, file)
}

fn owner(app: &mut App) -> Entity {
    app.world_mut()
        .spawn((
            super::super::state::GitState::default(),
            vmux_ecs::PagePresented,
        ))
        .id()
}

#[test]
fn hidden_pages_defer_read_jobs_until_presented() {
    let mut app = app();
    let webview = owner(&mut app);
    app.world_mut()
        .entity_mut(webview)
        .remove::<vmux_ecs::PagePresented>();
    {
        let mut state = app
            .world_mut()
            .get_mut::<super::super::state::GitState>(webview)
            .unwrap();
        state.snapshot.workspace = "/tmp/repository".to_string();
        state.snapshot.nonce = 1;
    }
    let revision = {
        let mut load = app
            .world_mut()
            .get_mut::<super::super::state::GitRepositoryLoadRevision>(webview)
            .unwrap();
        load.0 = load.0.wrapping_add(1).max(1);
        load.0
    };
    let job = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            RepositoryJob {
                path: "/tmp/repository".into(),
                refresh_catalogs: false,
                revision,
            },
        ))
        .id();

    app.update();

    assert!(app.world().get::<RepositoryJob>(job).is_some());
    assert!(app.world().get::<GitJobRunning>(job).is_none());

    app.world_mut()
        .entity_mut(webview)
        .insert(vmux_ecs::PagePresented);
    app.update();

    assert!(
        app.world().get::<GitJobRunning>(job).is_some()
            || app.world().get::<RepositoryJob>(job).is_none()
    );
}

#[test]
fn opening_page_starts_read_jobs_before_presentation() {
    let mut app = app();
    let webview = app
        .world_mut()
        .spawn((
            super::super::state::GitState::default(),
            vmux_ecs::PageTransition,
        ))
        .id();
    {
        let mut state = app
            .world_mut()
            .get_mut::<super::super::state::GitState>(webview)
            .unwrap();
        state.snapshot.workspace = "/tmp/repository".to_string();
        state.snapshot.nonce = 1;
    }
    let revision = {
        let mut load = app
            .world_mut()
            .get_mut::<super::super::state::GitRepositoryLoadRevision>(webview)
            .unwrap();
        load.0 = load.0.wrapping_add(1).max(1);
        load.0
    };
    let job = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            RepositoryJob {
                path: "/tmp/repository".into(),
                refresh_catalogs: false,
                revision,
            },
        ))
        .id();

    app.update();

    assert!(app.world().get::<GitJobRunning>(job).is_some());
}

#[test]
fn foreground_repository_load_waits_until_the_page_is_transitioning() {
    let mut app = app();
    let webview = owner(&mut app);
    app.world_mut()
        .entity_mut(webview)
        .remove::<vmux_ecs::PagePresented>();
    {
        let mut state = app
            .world_mut()
            .get_mut::<super::super::state::GitState>(webview)
            .unwrap();
        state.snapshot.workspace = "/tmp/repository".to_string();
        state.snapshot.nonce = 1;
    }
    let revision = {
        let mut load = app
            .world_mut()
            .get_mut::<super::super::state::GitRepositoryLoadRevision>(webview)
            .unwrap();
        load.0 = load.0.wrapping_add(1).max(1);
        load.0
    };
    let job = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            super::super::job::GitForegroundRead,
            RepositoryJob {
                path: "/tmp/repository".into(),
                refresh_catalogs: false,
                revision,
            },
        ))
        .id();

    app.update();

    assert!(app.world().get::<GitJobRunning>(job).is_none());

    app.world_mut()
        .entity_mut(webview)
        .insert(vmux_ecs::PageTransition);
    app.update();

    assert!(app.world().get::<GitJobRunning>(job).is_some());
}

#[test]
fn hidden_reads_do_not_block_an_accepted_mutation() {
    let (repo, file) = dirty_repo();
    let mut app = app();
    let webview = owner(&mut app);
    app.world_mut()
        .entity_mut(webview)
        .remove::<vmux_ecs::PagePresented>();
    let read = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            RepositoryJob {
                path: repo.path().to_path_buf(),
                refresh_catalogs: false,
                revision: 1,
            },
        ))
        .id();
    let mutation = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            GitRepository::at(repo.path()),
            StageJob { path: file },
        ))
        .id();

    app.update();

    assert!(app.world().get::<GitJobRunning>(read).is_none());
    assert!(app.world().get::<GitJobRunning>(mutation).is_some());
}

#[test]
fn jobs_for_one_webview_run_in_relationship_order() {
    let mut app = app();
    let webview = owner(&mut app);
    let root = tempfile::tempdir().unwrap();
    app.world_mut()
        .get_mut::<super::super::state::GitState>(webview)
        .unwrap()
        .snapshot
        .workspace = root.path().join("first").to_string_lossy().into_owned();
    let first = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            RepositoryJob {
                path: root.path().join("first"),
                refresh_catalogs: true,
                revision: 0,
            },
        ))
        .id();
    let second = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            RepositoryJob {
                path: root.path().join("first"),
                refresh_catalogs: true,
                revision: 0,
            },
        ))
        .id();

    assert_eq!(
        app.world()
            .get::<GitJobs>(webview)
            .unwrap()
            .iter()
            .collect::<Vec<_>>(),
        vec![first, second]
    );
    app.update();

    assert!(app.world().get::<GitJobRunning>(first).is_some());
    assert!(app.world().get::<RepositoryJob>(first).is_some());
    assert!(app.world().get::<RepositoryJob>(second).is_some());
    assert!(app.world().get::<GitJobRunning>(second).is_none());
}

#[test]
fn repository_requests_start_together_for_runtime_coalescing() {
    let repo = test_repo::init();
    let mut app = app();
    let first = owner(&mut app);
    let second = owner(&mut app);
    for owner in [first, second] {
        app.world_mut()
            .get_mut::<super::super::state::GitState>(owner)
            .unwrap()
            .snapshot
            .workspace = repo.path().to_string_lossy().into_owned();
    }
    app.world_mut().spawn((
        GitJob::new(first),
        RepositoryJob {
            path: repo.path().to_path_buf(),
            refresh_catalogs: true,
            revision: 0,
        },
    ));
    app.world_mut().spawn((
        GitJob::new(second),
        RepositoryJob {
            path: repo.path().to_path_buf(),
            refresh_catalogs: true,
            revision: 0,
        },
    ));

    app.update();

    let mut running = app
        .world_mut()
        .query_filtered::<Entity, (With<GitJobRunning>, With<RepositoryJob>)>();
    assert_eq!(running.iter(app.world()).count(), 2);
    let mut pending = app
        .world_mut()
        .query_filtered::<&RepositoryJob, Without<GitJobRunning>>();
    assert_eq!(pending.iter(app.world()).count(), 0);
}

#[test]
fn stale_repository_output_does_not_replace_a_newer_request() {
    let first = test_repo::init();
    let mut app = app();
    let webview = owner(&mut app);
    let mut state = app
        .world_mut()
        .get_mut::<super::super::state::GitState>(webview)
        .unwrap();
    state.snapshot.workspace = first.path().to_string_lossy().into_owned();
    state.snapshot.nonce = 2;
    let output = RepositorySnapshot(first.path())
        .load_summary()
        .map(Arc::new)
        .map_err(|error| GitOperationError { message: error.0 });
    let job = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            RepositoryJob {
                path: first.path().to_path_buf(),
                refresh_catalogs: true,
                revision: 1,
            },
            RepositoryOutput(output),
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(job).is_err());
    let state = app
        .world()
        .get::<super::super::state::GitState>(webview)
        .unwrap();
    assert_eq!(state.snapshot.workspace, first.path().to_string_lossy());
    assert!(state.snapshot.repository.is_none());
}

#[test]
fn stale_catalog_output_releases_loading_state() {
    let mut app = app();
    let webview = owner(&mut app);
    {
        let mut state = app
            .world_mut()
            .get_mut::<super::super::state::GitState>(webview)
            .unwrap();
        state.snapshot.workspace = "/tmp/repository".to_string();
        state.snapshot.nonce = 2;
        state.snapshot.local_branches.loading = true;
    }
    let generation = super::super::state::CatalogRevisionStarted::from((
        &mut *app
            .world_mut()
            .get_mut::<super::super::state::GitCatalogRevision>(webview)
            .unwrap(),
        GitCatalog::LocalBranches,
    ))
    .0;
    let job = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            CatalogJob {
                catalog: GitCatalog::LocalBranches,
                current_branch: String::new(),
                offset: 0,
                limit: 50,
                revision: 1,
                generation,
            },
            CatalogOutput {
                catalog: GitCatalog::LocalBranches,
                repo_root: "/tmp/repository".to_string(),
                offset: 0,
                revision: 1,
                generation,
                result: Err(GitOperationError {
                    message: "stale".to_string(),
                }),
            },
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(job).is_err());
    let state = app
        .world()
        .get::<super::super::state::GitState>(webview)
        .unwrap();
    assert!(!state.snapshot.local_branches.loading);
}

#[test]
fn stale_catalog_output_does_not_release_a_newer_load() {
    let mut app = app();
    let webview = owner(&mut app);
    {
        let mut state = app
            .world_mut()
            .get_mut::<super::super::state::GitState>(webview)
            .unwrap();
        state.snapshot.workspace = "/tmp/repository".to_string();
        state.snapshot.nonce = 2;
        state.snapshot.local_branches.loading = true;
    }
    let old_generation = {
        let mut revision = app
            .world_mut()
            .get_mut::<super::super::state::GitCatalogRevision>(webview)
            .unwrap();
        let old = super::super::state::CatalogRevisionStarted::from((
            &mut *revision,
            GitCatalog::LocalBranches,
        ))
        .0;
        let _ = super::super::state::CatalogRevisionStarted::from((
            &mut *revision,
            GitCatalog::LocalBranches,
        ));
        old
    };
    app.world_mut().spawn((
        GitJob::new(webview),
        CatalogOutput {
            catalog: GitCatalog::LocalBranches,
            repo_root: "/tmp/repository".to_string(),
            offset: 0,
            revision: 1,
            generation: old_generation,
            result: Err(GitOperationError {
                message: "stale".to_string(),
            }),
        },
    ));

    app.update();

    let state = app
        .world()
        .get::<super::super::state::GitState>(webview)
        .unwrap();
    assert!(state.snapshot.local_branches.loading);
}

#[test]
fn failed_diff_job_clears_loading_with_visible_error() {
    let mut app = app();
    let webview = owner(&mut app);
    let repo = test_repo::init();
    let request =
        crate::event::GitRepositoryRequest::at(repo.path().to_string_lossy().into_owned());
    let mut repository = GitRepositorySnapshot::loading(&request);
    repository.repo_root = repo.path().to_string_lossy().into_owned();
    repository.path.clone_from(&repository.repo_root);
    {
        let mut state = app
            .world_mut()
            .get_mut::<super::super::state::GitState>(webview)
            .unwrap();
        state.snapshot.workspace.clone_from(&repository.repo_root);
        state.snapshot.repository = Some(repository);
        state.snapshot.diff_loading = true;
        state.snapshot.loading = false;
    }
    app.world_mut()
        .entity_mut(webview)
        .insert(super::super::diff::GitDiffQuery::for_test(7));
    let job = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            GitRepository::at(repo.path()),
            DiffJob {
                path: PathBuf::new(),
                scope: DiffScope::file(),
                branch_paths: Vec::new(),
                cached_source: None,
                branch_source: PathBuf::new(),
                branch_merge_base: String::new(),
                branch_top_line: 0,
                branch_has_more: false,
                generation: 7,
                top_line: 0,
                rows: 50,
                content: None,
            },
            FailureOutput(GitOperationError {
                message: "worker failed".to_string(),
            }),
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(job).is_err());
    let state = app
        .world()
        .get::<super::super::state::GitState>(webview)
        .unwrap();
    assert!(!state.snapshot.diff_loading);
    let viewport = state.snapshot.diff_viewport.as_ref().unwrap();
    assert_eq!(viewport.generation, 7);
    assert_eq!(viewport.error, "worker failed");
}

#[test]
fn stale_operation_output_does_not_mutate_a_different_repository() {
    let first = test_repo::init();
    let second = test_repo::init();
    let mut app = App::new();
    app.add_plugins((vmux_job::JobsPlugin, JobPlugin));
    let request =
        crate::event::GitRepositoryRequest::at(second.path().to_string_lossy().into_owned());
    let mut repository = GitRepositorySnapshot::loading(&request);
    repository.path = second.path().to_string_lossy().into_owned();
    repository.repo_root = repository.path.clone();
    let webview = app
        .world_mut()
        .spawn(super::super::state::GitState {
            snapshot: crate::state::GitPageSnapshot {
                workspace: repository.repo_root.clone(),
                repository: Some(repository),
                ..Default::default()
            },
        })
        .id();
    let job = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            OperationOutput {
                repository: first.path().to_path_buf(),
                result: GitOperationResult {
                    operation: "fetch".to_string(),
                    ok: true,
                    message: "fetched".to_string(),
                },
                status: None,
            },
        ))
        .id();

    app.update();

    assert!(app.world().get::<GitJob>(job).is_none());
    assert_eq!(
        app.world().get::<OperationState>(job),
        Some(&OperationState::Succeeded)
    );
    let state = app
        .world()
        .get::<super::super::state::GitState>(webview)
        .unwrap();
    assert!(state.snapshot.result.is_none());
    assert_eq!(state.snapshot.nonce, 0);
}

#[test]
fn stale_operation_failure_does_not_mutate_a_different_repository() {
    let first = test_repo::init();
    let second = test_repo::init();
    let mut app = App::new();
    app.add_plugins((vmux_job::JobsPlugin, JobPlugin));
    let request =
        crate::event::GitRepositoryRequest::at(second.path().to_string_lossy().into_owned());
    let mut repository = GitRepositorySnapshot::loading(&request);
    repository.path = second.path().to_string_lossy().into_owned();
    repository.repo_root = repository.path.clone();
    let webview = app
        .world_mut()
        .spawn(super::super::state::GitState {
            snapshot: crate::state::GitPageSnapshot {
                workspace: repository.repo_root.clone(),
                repository: Some(repository),
                loading: false,
                ..Default::default()
            },
        })
        .id();
    let operation = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            GitRepository::at(first.path()),
            FailureOutput(GitOperationError {
                message: "worker failed".to_string(),
            }),
        ))
        .id();

    app.update();

    let state = app
        .world()
        .get::<super::super::state::GitState>(webview)
        .unwrap();
    assert!(state.snapshot.message.is_empty());
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
    assert_eq!(
        (app.world()
            .get::<vmux_ecs::OperationError>(operation)
            .unwrap())
        .0
        .as_str(),
        "worker failed"
    );
    assert!(app.world().get::<GitJob>(operation).is_none());
}

#[test]
fn removing_a_git_owner_retains_its_canceled_operation() {
    let mut app = App::new();
    app.add_plugins((vmux_job::JobsPlugin, JobPlugin));
    let owner = app.world_mut().spawn_empty().id();
    let operation = app.world_mut().spawn(GitJob::new(owner)).id();
    app.world_mut().entity_mut(owner).despawn();

    app.update();

    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Canceled)
    );
    assert!(app.world().get::<GitJob>(operation).is_none());
}

#[test]
fn stale_catalog_failure_does_not_release_a_newer_load() {
    let repo = test_repo::init();
    let mut app = App::new();
    app.add_plugins(DeliverPlugin);
    let request =
        crate::event::GitRepositoryRequest::at(repo.path().to_string_lossy().into_owned());
    let mut repository = GitRepositorySnapshot::loading(&request);
    repository.path = repo.path().to_string_lossy().into_owned();
    repository.repo_root = repository.path.clone();
    let webview = app
        .world_mut()
        .spawn(super::super::state::GitState {
            snapshot: crate::state::GitPageSnapshot {
                workspace: repository.repo_root.clone(),
                repository: Some(repository),
                local_branches: crate::state::GitCatalogProgress {
                    loading: true,
                    ..Default::default()
                },
                loading: false,
                ..Default::default()
            },
        })
        .id();
    let stale = {
        let mut revision = app
            .world_mut()
            .get_mut::<super::super::state::GitCatalogRevision>(webview)
            .unwrap();
        let stale = super::super::state::CatalogRevisionStarted::from((
            &mut *revision,
            GitCatalog::LocalBranches,
        ))
        .0;
        let _ = super::super::state::CatalogRevisionStarted::from((
            &mut *revision,
            GitCatalog::LocalBranches,
        ));
        stale
    };
    app.world_mut().spawn((
        GitJob::new(webview),
        GitRepository::at(repo.path()),
        CatalogJob {
            catalog: GitCatalog::LocalBranches,
            current_branch: "main".to_string(),
            offset: 0,
            limit: 40,
            revision: 1,
            generation: stale,
        },
        FailureOutput(GitOperationError {
            message: "worker failed".to_string(),
        }),
    ));

    app.update();

    let state = app
        .world()
        .get::<super::super::state::GitState>(webview)
        .unwrap();
    assert!(state.snapshot.local_branches.loading);
    assert!(state.snapshot.message.is_empty());
}

#[test]
fn jobs_are_despawned_when_their_owner_loses_git_state() {
    let mut app = app();
    let webview = owner(&mut app);
    let job = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            RepositoryJob {
                path: PathBuf::from("/tmp/repository"),
                refresh_catalogs: true,
                revision: 0,
            },
        ))
        .id();
    app.world_mut()
        .entity_mut(webview)
        .remove::<super::super::state::GitState>();

    app.update();

    assert!(app.world().get_entity(job).is_err());
}

#[test]
fn running_diff_job_keeps_its_cancel_marker() {
    let (repo, file) = dirty_repo();
    let mut app = app();
    let webview = owner(&mut app);
    let job = app
        .world_mut()
        .spawn((
            GitJob::new(webview),
            GitRepository::at(repo.path()),
            DiffJob {
                path: file,
                scope: DiffScope::file(),
                branch_paths: Vec::new(),
                cached_source: None,
                branch_source: PathBuf::new(),
                branch_merge_base: String::new(),
                branch_top_line: 0,
                branch_has_more: false,
                generation: 7,
                top_line: 0,
                rows: 50,
                content: None,
            },
        ))
        .id();

    app.update();

    assert!(app.world().get::<GitJobRunning>(job).is_some());
    assert!(app.world().get::<DiffJob>(job).is_some());
}

#[test]
fn diff_job_emits_projected_viewport() {
    let (repo, file) = dirty_repo();
    let mut app = app();
    let webview = owner(&mut app);
    app.world_mut().spawn((
        GitJob::new(webview),
        GitRepository::at(repo.path()),
        DiffJob {
            path: file,
            scope: DiffScope::file(),
            branch_paths: Vec::new(),
            cached_source: None,
            branch_source: PathBuf::new(),
            branch_merge_base: String::new(),
            branch_top_line: 0,
            branch_has_more: false,
            generation: 7,
            top_line: 0,
            rows: 50,
            content: None,
        },
    ));

    assert!(matches!(
        captured(&mut app).diffs.as_slice(),
        [GitDiffViewport { generation: 7, .. }]
    ));
}

#[test]
fn stage_job_emits_result_then_fresh_status() {
    let (repo, file) = dirty_repo();
    let mut app = app();
    let webview = owner(&mut app);
    app.world_mut().spawn((
        GitJob::new(webview),
        GitRepository::at(repo.path()),
        StageJob { path: file },
    ));

    let captured = captured(&mut app);
    let [output] = captured.operations.as_slice() else {
        panic!("unexpected: {:?}", captured.operations);
    };
    assert!(output.result.ok);
    assert!(matches!(
        &output.status,
        Some(Ok(status)) if status.file_status == FileStatus::Staged
    ));
}

#[test]
fn diff_on_non_repo_emits_empty_viewport() {
    let dir = tempfile::tempdir().unwrap();
    let file = test_repo::write(dir.path(), "loose.txt", "x");
    let mut app = app();
    let webview = owner(&mut app);
    app.world_mut().spawn((
        GitJob::new(webview),
        GitRepository::at(dir.path()),
        DiffJob {
            path: file,
            scope: DiffScope::file(),
            branch_paths: Vec::new(),
            cached_source: None,
            branch_source: PathBuf::new(),
            branch_merge_base: String::new(),
            branch_top_line: 0,
            branch_has_more: false,
            generation: 7,
            top_line: 0,
            rows: 50,
            content: None,
        },
    ));

    assert!(matches!(
        captured(&mut app).diffs.as_slice(),
        [GitDiffViewport {
            generation: 7,
            total_lines: 0,
            lines,
            markers,
            ..
        }] if lines.is_empty() && markers.is_empty()
    ));
}

#[test]
fn markers_classify_modified_added_and_deleted_lines() {
    let context = |no| DiffLine {
        kind: DiffKind::Context,
        old_no: Some(no),
        new_no: Some(no),
        hunk: None,
        spans: Vec::new(),
    };
    let lines = vec![
        DiffLine {
            kind: DiffKind::Remove,
            old_no: Some(2),
            new_no: None,
            hunk: None,
            spans: Vec::new(),
        },
        DiffLine {
            kind: DiffKind::Add,
            old_no: None,
            new_no: Some(2),
            hunk: None,
            spans: Vec::new(),
        },
        context(3),
        DiffLine {
            kind: DiffKind::Add,
            old_no: None,
            new_no: Some(8),
            hunk: Some(1),
            spans: Vec::new(),
        },
        DiffLine {
            kind: DiffKind::Remove,
            old_no: Some(12),
            new_no: None,
            hunk: Some(2),
            spans: Vec::new(),
        },
        context(12),
    ];

    let markers = DiffLineMarkers(&lines).collect();

    assert!(markers.contains(&GitLineMarker {
        line: 2,
        status: GitLineStatus::Modified,
    }));
    assert!(markers.contains(&GitLineMarker {
        line: 8,
        status: GitLineStatus::Added,
    }));
    assert!(markers.contains(&GitLineMarker {
        line: 12,
        status: GitLineStatus::Deleted,
    }));
}
