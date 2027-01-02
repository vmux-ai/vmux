use bevy_ecs::prelude::Entity;
use rkyv::rancor;
use vmux_api::ProjectRow;
use vmux_api::git::GitDiffAppend;

use super::*;

#[test]
fn repository_selection_replaces_stale_content_immediately() {
    let mut state = RepositoryUiState::default();
    state.snapshot.repository = Some(repository_with_branches());
    state.snapshot.branch_files = vec![BranchFileEntry {
        path: "old.rs".into(),
        path_bytes: b"old.rs".to_vec(),
        previous_path: None,
        previous_path_bytes: None,
        change: crate::event::PathChange::Modified,
    }];
    state.snapshot.diff_viewport = Some(GitDiffViewport {
        generation: 1,
        revision: 1,
        first_line: 0,
        total_lines: 1,
        has_more: false,
        lines: vec![diff_line(1)],
        markers: Vec::new(),
        error: String::new(),
    });
    let request = crate::event::RepositoryRequest {
        page: Entity::PLACEHOLDER,
        path: "/tmp/next".into(),
        label: "next".into(),
        branch: "feature".into(),
        commit: String::new(),
        request_id: 7,
    };

    let nonce = state.snapshot.nonce.wrapping_add(1).max(1);
    state.snapshot = PageSnapshot::from((&request, nonce));
    state.controller = PageControllerState {
        selected_branch: request.branch.clone(),
        ..Default::default()
    };
    state.diff_updates.clear();

    let repository = state.snapshot.repository.as_ref().unwrap();
    assert_eq!(repository.repo_root, "/tmp/next");
    assert_eq!(repository.repo_name, "next");
    assert_eq!(repository.branch, "feature");
    assert_eq!(state.snapshot.repository_request_id, 7);
    assert!(state.snapshot.branch_files.is_empty());
    assert!(state.snapshot.diff_viewport.is_none());
    assert!(state.snapshot.diff_loading);
    assert_eq!(state.controller.selected_branch, "feature");
}

#[test]
fn repository_projection_discards_stale_diff_updates() {
    let mut state = RepositoryUiState::default();
    state.snapshot.workspace = "/tmp/old".into();
    state.snapshot.repository_request_id = 4;
    state.diff_updates.push(DiffAppend {
        viewport: GitDiffViewport {
            generation: 1,
            revision: 1,
            first_line: 0,
            total_lines: 1,
            has_more: false,
            lines: vec![diff_line(1)],
            markers: Vec::new(),
            error: String::new(),
        },
        rows_from: 0,
        rows: vec![GitDiffRow::Line(0)],
    });
    state.selection_reveal = Some(SelectionReveal {
        id: "old.rs".into(),
        revision: 2,
    });
    let snapshot = PageSnapshot {
        workspace: "/tmp/next".into(),
        repository_request_id: 5,
        ..Default::default()
    };

    vmux_api::UiStateProjection::apply(
        &mut state,
        RepositoryUiStatePatch {
            snapshot: Some(Box::new(snapshot)),
            ..Default::default()
        },
    );

    assert!(state.diff_updates.is_empty());
    assert!(state.selection_reveal.is_none());
}

#[test]
fn catalog_patch_appends_without_replacing_the_snapshot() {
    let mut state = RepositoryUiState::default();
    state.snapshot.repository = Some(repository_with_branches());
    state.snapshot.diff_loading = true;
    let mut branch = state.snapshot.repository.as_ref().unwrap().branches[1].clone();
    branch.name = "release".to_string();
    vmux_api::UiStateProjection::apply(
        &mut state,
        RepositoryUiStatePatch {
            catalog: Some(Box::new(CatalogPatch {
                catalog: GitCatalog::LocalBranches,
                offset: 2,
                entries: Some(CatalogEntries::LocalBranches(vec![branch])),
                progress: CatalogProgress {
                    initialized: true,
                    loaded: true,
                    ..Default::default()
                },
                message: None,
            })),
            ..Default::default()
        },
    );

    assert_eq!(
        state
            .snapshot
            .repository
            .as_ref()
            .unwrap()
            .branches
            .iter()
            .map(|branch| branch.name.as_str())
            .collect::<Vec<_>>(),
        ["main", "feature", "release"]
    );
    assert!(state.snapshot.diff_loading);
}

#[test]
fn branch_file_patch_replaces_then_appends_pages() {
    let mut state = RepositoryUiState::default();
    let file = |path: &str| BranchFileEntry {
        path: path.to_string(),
        path_bytes: path.as_bytes().to_vec(),
        previous_path: None,
        previous_path_bytes: None,
        change: crate::event::PathChange::Modified,
    };
    for patch in [
        BranchFilesPatch {
            reference: "feature".to_string(),
            base_ref: Some("main".to_string()),
            diff_paths: Some(vec!["a.rs".to_string(), "b.rs".to_string()]),
            page: Some(BranchFilesPagePatch {
                offset: 0,
                files: vec![file("a.rs")],
                total: 2,
                has_more: true,
            }),
            diff_loading: Some(true),
            loading: false,
            error: String::new(),
        },
        BranchFilesPatch {
            reference: "feature".to_string(),
            base_ref: None,
            diff_paths: None,
            page: Some(BranchFilesPagePatch {
                offset: 1,
                files: vec![file("b.rs")],
                total: 2,
                has_more: false,
            }),
            diff_loading: None,
            loading: false,
            error: String::new(),
        },
    ] {
        vmux_api::UiStateProjection::apply(
            &mut state,
            RepositoryUiStatePatch {
                branch_files: Some(Box::new(patch)),
                ..Default::default()
            },
        );
    }

    assert_eq!(
        state
            .snapshot
            .branch_files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        ["a.rs", "b.rs"]
    );
    assert_eq!(state.snapshot.branch_files_base_ref, "main");
    assert!(!state.snapshot.branch_files_has_more);
    assert!(state.snapshot.diff_loading);
}

fn repository_with_branches() -> RepositorySnapshot {
    RepositorySnapshot {
        path: "/tmp/repo".to_string(),
        repo_root: "/tmp/repo".to_string(),
        repo_name: "repo".to_string(),
        is_worktree: false,
        branch: "main".to_string(),
        base_ref: "main".to_string(),
        upstream: "origin/main".to_string(),
        ahead: 0,
        behind: 0,
        files: Vec::new(),
        commits: Vec::new(),
        branches: vec![
            crate::event::BranchEntry {
                name: "main".to_string(),
                current: true,
                upstream: "origin/main".to_string(),
                checkout: "/tmp/repo".to_string(),
                short_sha: String::new(),
                ahead: 0,
                behind: 0,
                changed_files: 0,
                insertions: 0,
                deletions: 0,
            },
            crate::event::BranchEntry {
                name: "feature".to_string(),
                current: false,
                upstream: "origin/feature".to_string(),
                checkout: String::new(),
                short_sha: String::new(),
                ahead: 0,
                behind: 0,
                changed_files: 0,
                insertions: 0,
                deletions: 0,
            },
        ],
        remote_branches: Vec::new(),
        tags: Vec::new(),
        stashes: Vec::new(),
    }
}

fn diff_line(number: u32) -> crate::event::DiffLine {
    crate::event::DiffLine {
        kind: crate::event::DiffKind::Context,
        old_no: Some(number),
        new_no: Some(number),
        hunk: None,
        spans: Vec::new(),
    }
}

#[test]
fn snapshot_round_trips_through_ui_state() {
    let event = <RepositoryUiState as vmux_api::UiState>::from_updates(
        None,
        vec![
            PageContext {
                working_directory: "/tmp".to_string(),
                page_url: "repo://tmp/repo".to_string(),
            }
            .into(),
            PageSnapshot {
                workspace: "/tmp/repo".to_string(),
                ..Default::default()
            }
            .into(),
            Projects {
                rows: vec![ProjectRow {
                    path: "/tmp/repo".to_string(),
                    label: "repo".to_string(),
                    ..Default::default()
                }],
            }
            .into(),
        ],
    );
    let bytes = rkyv::to_bytes::<rancor::Error>(&event).unwrap();
    let decoded = rkyv::from_bytes::<RepositoryUiState, rancor::Error>(&bytes).unwrap();

    assert_eq!(
        decoded
            .context
            .as_ref()
            .map(|context| context.working_directory.as_str()),
        Some("/tmp")
    );
    assert_eq!(decoded.snapshot.workspace, "/tmp/repo");
    assert_eq!(decoded.projects.rows[0].path, "/tmp/repo");
}

#[test]
fn diff_pages_append_without_discarding_loaded_lines() {
    let mut snapshot = PageSnapshot {
        diff_viewport: Some(GitDiffViewport {
            generation: 3,
            revision: 1,
            first_line: 0,
            total_lines: 4,
            has_more: true,
            lines: vec![diff_line(1), diff_line(2)],
            markers: Vec::new(),
            error: String::new(),
        }),
        ..Default::default()
    };
    let next = GitDiffViewport {
        generation: 3,
        revision: 2,
        first_line: 2,
        total_lines: 4,
        has_more: false,
        lines: vec![diff_line(3), diff_line(4)],
        markers: Vec::new(),
        error: String::new(),
    };

    assert!(
        snapshot
            .diff_viewport
            .as_mut()
            .is_some_and(|current| bool::from(GitDiffAppend(current, &next)))
    );
    let viewport = snapshot.diff_viewport.unwrap();
    assert_eq!(viewport.lines.len(), 4);
    assert_eq!(viewport.revision, 2);
}

#[test]
fn incremental_diff_projection_matches_full_projection() {
    let mut lines = (1..=120).map(diff_line).collect::<Vec<_>>();
    lines[20].kind = DiffKind::Add;
    lines[68].kind = DiffKind::Remove;
    lines[94].kind = DiffKind::Add;
    let mut snapshot = PageSnapshot {
        diff_viewport: Some(GitDiffViewport {
            generation: 5,
            revision: 1,
            first_line: 0,
            total_lines: 120,
            has_more: true,
            lines: lines[..70].to_vec(),
            markers: Vec::new(),
            error: String::new(),
        }),
        ..Default::default()
    };
    snapshot.diff_rows = DiffRowsPatch::from((
        snapshot.diff_viewport.as_ref().unwrap().lines.as_slice(),
        &[][..],
        PageSnapshot::DIFF_CONTEXT_LINES,
        0,
    ))
    .rows;

    let update = DiffAppend::try_from((
        &mut snapshot,
        GitDiffViewport {
            generation: 5,
            revision: 2,
            first_line: 70,
            total_lines: 120,
            has_more: false,
            lines: lines[70..].to_vec(),
            markers: Vec::new(),
            error: String::new(),
        },
        &[][..],
    ))
    .unwrap();
    let expected_rows = DiffRowsPatch::from((
        snapshot.diff_viewport.as_ref().unwrap().lines.as_slice(),
        &[][..],
        PageSnapshot::DIFF_CONTEXT_LINES,
        0,
    ))
    .rows;

    assert_eq!(snapshot.diff_rows, expected_rows);
    assert!(update.rows.len() < expected_rows.len());
}

#[test]
fn diff_append_update_stays_bounded() {
    let first = PageSnapshot {
        diff_loading: true,
        diff_viewport: Some(GitDiffViewport {
            generation: 3,
            revision: 1,
            first_line: 0,
            total_lines: 4,
            has_more: true,
            lines: vec![diff_line(1), diff_line(2)],
            markers: Vec::new(),
            error: String::new(),
        }),
        ..Default::default()
    };
    let event = <RepositoryUiState as vmux_api::UiState>::from_updates(
        None,
        vec![
            first.into(),
            DiffAppend {
                viewport: GitDiffViewport {
                    generation: 3,
                    revision: 2,
                    first_line: 2,
                    total_lines: 4,
                    has_more: false,
                    lines: vec![diff_line(3), diff_line(4)],
                    markers: Vec::new(),
                    error: String::new(),
                },
                rows_from: 0,
                rows: vec![GitDiffRow::Line(0), GitDiffRow::Line(3)],
            }
            .into(),
        ],
    );
    let bytes = rkyv::to_bytes::<rancor::Error>(&event).unwrap();
    let decoded = rkyv::from_bytes::<RepositoryUiState, rancor::Error>(&bytes).unwrap();

    assert!(decoded.snapshot.diff_loading);
    assert_eq!(decoded.snapshot.diff_viewport.unwrap().lines.len(), 2);
    assert_eq!(decoded.diff_updates.len(), 1);
    assert_eq!(decoded.diff_updates[0].viewport.lines.len(), 2);
    let retained = vmux_api::UiState::retained(&event).unwrap();
    assert!(retained.diff_updates.is_empty());
}

#[test]
fn diff_append_batch_preserves_every_update() {
    let first = PageSnapshot {
        diff_loading: true,
        diff_viewport: Some(GitDiffViewport {
            generation: 4,
            revision: 1,
            first_line: 0,
            total_lines: 4,
            has_more: true,
            lines: vec![diff_line(1), diff_line(2)],
            markers: Vec::new(),
            error: String::new(),
        }),
        diff_rows: vec![GitDiffRow::Line(0)],
        ..Default::default()
    };
    let event = <RepositoryUiState as vmux_api::UiState>::from_updates(
        None,
        vec![
            first.into(),
            DiffAppend {
                viewport: GitDiffViewport {
                    generation: 3,
                    revision: 2,
                    first_line: 2,
                    total_lines: 4,
                    has_more: false,
                    lines: vec![diff_line(3), diff_line(4)],
                    markers: Vec::new(),
                    error: String::new(),
                },
                rows_from: 0,
                rows: vec![GitDiffRow::Line(3)],
            }
            .into(),
            DiffAppend {
                viewport: GitDiffViewport {
                    generation: 4,
                    revision: 2,
                    first_line: 2,
                    total_lines: 5,
                    has_more: true,
                    lines: vec![diff_line(5)],
                    markers: Vec::new(),
                    error: String::new(),
                },
                rows_from: 1,
                rows: vec![GitDiffRow::Line(2)],
            }
            .into(),
        ],
    );
    let bytes = rkyv::to_bytes::<rancor::Error>(&event).unwrap();
    let decoded = rkyv::from_bytes::<RepositoryUiState, rancor::Error>(&bytes).unwrap();

    assert!(decoded.snapshot.diff_loading);
    assert_eq!(decoded.snapshot.diff_viewport.unwrap().lines.len(), 2);
    assert_eq!(decoded.snapshot.diff_rows, [GitDiffRow::Line(0)]);
    assert_eq!(decoded.diff_updates.len(), 2);
    let update = &decoded.diff_updates[1];
    assert_eq!(update.viewport.generation, 4);
    assert_eq!(update.rows_from, 1);
}
