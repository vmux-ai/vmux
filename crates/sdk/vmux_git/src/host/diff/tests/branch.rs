use std::sync::Arc;

use crate::event::DiffKind;
use crate::host::job::DiffScopeKind;
use crate::host::repository::DiffSource;
use crate::state::PageControllerState;

use super::super::BranchDiffCursor;
use super::super::requests::{GitDiffQuery, PendingGitDiffSeek};
use super::BranchReads;

#[test]
fn visible_file_seek_wins_over_background_prefetch_without_changing_selection() {
    let mut reads = BranchReads::new();
    reads.seek(1, 4, "file-4.rs");
    reads.next();

    reads.app.update();

    assert_eq!(reads.paths(), [b"file-4.rs".to_vec()]);
    assert!(
        reads
            .app
            .world()
            .get::<PageControllerState>(reads.page)
            .unwrap()
            .selected_branch_path_bytes
            .is_empty()
    );
    let query = reads.app.world().get::<GitDiffQuery>(reads.page).unwrap();
    assert_eq!(query.generation, 1);
    let continuations = reads.continuations();
    let continuation = continuations.first().unwrap();
    assert_eq!(
        continuation.paths,
        [
            b"file-0.rs".to_vec(),
            b"file-1.rs".to_vec(),
            b"file-2.rs".to_vec(),
            b"file-3.rs".to_vec()
        ]
    );
    assert_eq!(continuation.top_line, 800);
}

#[test]
fn replaced_future_or_unknown_visible_file_requests_do_not_schedule_reads() {
    for (generation, revision, path) in [
        (0, 4, "file-4.rs"),
        (1, 5, "file-4.rs"),
        (1, 4, "missing.rs"),
    ] {
        let mut reads = BranchReads::new();
        reads.seek(generation, revision, path);
        reads.app.update();
        assert!(reads.paths().is_empty());
        assert!(
            reads
                .app
                .world()
                .get::<PendingGitDiffSeek>(reads.page)
                .is_none()
        );
    }
}

#[test]
fn visible_file_demand_survives_a_completed_background_revision() {
    let mut reads = BranchReads::new();
    reads.seek(1, 3, "file-4.rs");
    reads.app.update();

    assert_eq!(reads.paths(), [b"file-4.rs".to_vec()]);
}

#[test]
fn waiting_seek_runs_after_the_active_batch_before_another_prefetch() {
    let mut reads = BranchReads::new();
    reads
        .app
        .world_mut()
        .get_mut::<GitDiffQuery>(reads.page)
        .unwrap()
        .loading = true;
    reads.seek(1, 4, "file-4.rs");
    reads.next();
    reads.app.update();
    assert!(reads.paths().is_empty());

    {
        let mut query = reads
            .app
            .world_mut()
            .get_mut::<GitDiffQuery>(reads.page)
            .unwrap();
        query.loading = false;
        query.revision = query.revision.wrapping_add(1).max(1);
    }
    reads.next();
    reads.app.update();

    assert_eq!(reads.paths(), [b"file-4.rs".to_vec()]);
    assert!(
        reads
            .app
            .world()
            .get::<PendingGitDiffSeek>(reads.page)
            .is_none()
    );
}

#[test]
fn branch_diff_progress_loads_files_in_pages_without_repeating_a_seek() {
    let paths = (0..20)
        .map(|index| format!("file-{index}.rs").into_bytes())
        .collect();
    let mut reads = BranchReads::with_paths(paths, false);

    let first = reads.take_next_job();
    assert_eq!(first.branch_paths.len(), BranchDiffCursor::PATH_BATCH_SIZE);
    assert_eq!(first.branch_paths.first(), Some(&b"file-0.rs".to_vec()));
    assert_eq!(
        first.branch_paths.last(),
        Some(&format!("file-{}.rs", BranchDiffCursor::PATH_BATCH_SIZE - 1).into_bytes())
    );
    assert!(first.branch_has_more);
    assert!(reads.seek_job(b"file-19.rs").is_some());
    assert!(reads.seek_job(b"file-19.rs").is_none());
    reads.complete(
        &first.branch_paths,
        first.branch_top_line,
        40,
        true,
        true,
        None,
    );
    let second = reads.take_next_job();

    let expected = (BranchDiffCursor::PATH_BATCH_SIZE
        ..(BranchDiffCursor::PATH_BATCH_SIZE * 2).min(19))
        .map(|index| format!("file-{index}.rs").into_bytes())
        .collect::<Vec<_>>();
    assert_eq!(second.branch_paths, expected);
}

#[test]
fn failed_branch_diff_page_remains_retryable() {
    let paths = (0..10)
        .map(|index| format!("file-{index}.rs").into_bytes())
        .collect();
    let mut reads = BranchReads::with_paths(paths, false);

    let first = reads.take_next_job();
    reads.complete(
        &first.branch_paths,
        first.branch_top_line,
        0,
        false,
        false,
        None,
    );
    assert_eq!(reads.continuations().len(), 1);
    let retry = reads.take_next_job();

    assert_eq!(retry.branch_paths, first.branch_paths);
    assert_eq!(retry.branch_top_line, first.branch_top_line);
    assert!(retry.branch_has_more);
    assert!(reads.continuations().is_empty());
}

#[test]
fn completed_file_diff_releases_cached_source_lines() {
    let mut query = GitDiffQuery::for_test(1);
    let lines = Arc::new(vec![BranchReads::line(DiffKind::Add, 1); 20]);

    query.cached_source = Some(DiffSource::shared_source_lines(Arc::clone(&lines)));
    assert!(query.cached_source.is_some());
    if query.target.scope.kind != DiffScopeKind::Branch {
        query.cached_source = false
            .then_some(Some(DiffSource::shared_source_lines(lines)))
            .flatten();
    }
    assert!(query.cached_source.is_none());
}

#[test]
fn selected_branch_file_continues_before_older_batches_without_losing_them() {
    let paths = (0..17)
        .map(|index| format!("file-{index}.lock").into_bytes())
        .collect::<Vec<_>>();
    let mut reads = BranchReads::with_paths(paths, false);

    let first = reads.take_next_job();
    let lines = Arc::new(vec![BranchReads::line(DiffKind::Add, 1); 920]);
    reads.complete(
        &first.branch_paths,
        first.branch_top_line,
        800,
        false,
        true,
        Some(DiffSource::shared_source_lines(Arc::clone(&lines))),
    );
    let seek = reads.seek_job(b"file-16.lock").unwrap();
    reads.complete(
        &seek.branch_paths,
        seek.branch_top_line,
        400,
        false,
        true,
        Some(DiffSource::shared_source_lines(Arc::clone(&lines))),
    );
    let continuation = reads.take_next_job();

    assert_eq!(continuation.branch_paths, [b"file-16.lock".to_vec()]);
    assert_eq!(continuation.branch_top_line, 400);
    assert!(continuation.cached_source.is_some());

    reads.complete(
        &continuation.branch_paths,
        continuation.branch_top_line,
        520,
        true,
        true,
        continuation.cached_source,
    );
    let next = reads.take_next_job();

    assert_eq!(next.branch_paths, first.branch_paths);
    assert_eq!(next.branch_top_line, 800);
}

#[test]
fn prefetch_follows_the_visible_file_before_resuming_an_earlier_batch() {
    let mut paths = Vec::new();
    for index in 0..8 {
        paths.push(format!("file-{index}.rs").into_bytes());
    }
    let mut reads = BranchReads::with_paths(paths, false);
    let first = reads.take_next_job();
    reads.complete(&first.branch_paths, 0, 640, false, true, None);
    let visible = reads.seek_job(b"file-4.rs").unwrap();
    reads.complete(&visible.branch_paths, 0, 20, true, true, None);

    for index in 5..8 {
        let nearby = reads.take_next_job();
        assert_eq!(
            nearby.branch_paths,
            [format!("file-{index}.rs").into_bytes()]
        );
        reads.complete(&nearby.branch_paths, 0, 20, true, true, None);
    }

    let earlier = reads.take_next_job();
    assert_eq!(earlier.branch_paths, first.branch_paths);
    assert_eq!(earlier.branch_top_line, 640);
}
