use std::collections::HashSet;
#[cfg(target_os = "linux")]
use std::ffi::OsString;
use std::fs::{FileTimes, OpenOptions};
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStringExt;
use std::time::{Duration, SystemTime};

use crate::core::worktree::CheckoutInfo;
use crate::event::{DiffKind, FileStatus, GitBranchEntry, GitRepositorySnapshot};

#[cfg(target_os = "linux")]
use super::super::RequestPath;
use super::super::{GitCommand, GitRepository, test_repo};

#[test]
fn branch_operations_create_and_delete_a_branch() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "initial"]);

    let repository = GitRepository::at(repo.path());
    crate::core::repository::operations::GitRepositoryActions(&repository)
        .create_branch("feature", "main")
        .unwrap();
    assert!(
        GitBranchEntry::local(repo.path(), "main")
            .unwrap()
            .iter()
            .any(|branch| branch.name == "feature")
    );

    crate::core::repository::operations::GitRepositoryActions(&repository)
        .delete_branch("feature")
        .unwrap();
    assert!(
        GitBranchEntry::local(repo.path(), "main")
            .unwrap()
            .iter()
            .all(|branch| branch.name != "feature")
    );
}

#[test]
fn local_branches_put_current_and_checked_out_branches_first() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "initial"]);
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    checkout
        .add_worktree(&repo.path().join(".worktrees/held"), "held", "main")
        .unwrap();
    test_repo::run(repo.path(), &["branch", "loose", "main"]);

    let branches = GitBranchEntry::local(repo.path(), "main").unwrap();
    let names = branches
        .iter()
        .map(|branch| branch.name.as_str())
        .collect::<Vec<_>>();

    assert_eq!(names, ["main", "held", "loose"]);
}

#[test]
fn stash_operations_preserve_and_restore_tracked_and_untracked_changes() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "tracked.txt", "one\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "initial"]);
    test_repo::write(repo.path(), "tracked.txt", "two\n");
    test_repo::write(repo.path(), "untracked.txt", "new\n");

    let git = GitRepository::at(repo.path());
    crate::core::repository::operations::GitRepositoryActions(&git)
        .stash_push()
        .unwrap();

    let repository = GitRepositorySnapshot::load(repo.path()).unwrap();
    assert!(repository.files.is_empty());
    assert_eq!(repository.stashes.len(), 1);
    let reference = repository.stashes[0].reference.clone();

    crate::core::repository::operations::GitRepositoryActions(&git)
        .stash_pop(&reference)
        .unwrap();

    assert_eq!(
        std::fs::read_to_string(repo.path().join("tracked.txt")).unwrap(),
        "two\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.path().join("untracked.txt")).unwrap(),
        "new\n"
    );
    assert!(
        GitRepositorySnapshot::load(repo.path())
            .unwrap()
            .stashes
            .is_empty()
    );

    crate::core::repository::operations::GitRepositoryActions(&git)
        .stash_push()
        .unwrap();
    let reference = GitRepositorySnapshot::load(repo.path()).unwrap().stashes[0]
        .reference
        .clone();
    crate::core::repository::operations::GitRepositoryActions(&git)
        .stash_drop(&reference)
        .unwrap();
    assert!(
        GitRepositorySnapshot::load(repo.path())
            .unwrap()
            .stashes
            .is_empty()
    );
}

#[test]
fn cherry_pick_and_revert_apply_selected_commit() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "base.txt", "base\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(repo.path(), &["switch", "-qc", "feature"]);
    test_repo::write(repo.path(), "feature.txt", "feature\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "feature"]);
    let (commit, _, ok) = GitCommand::read(repo.path(), &["rev-parse", "HEAD"]).unwrap();
    assert!(ok);
    let commit = commit.trim().to_string();
    test_repo::run(repo.path(), &["switch", "main"]);

    let repository = GitRepository::at(repo.path());
    crate::core::repository::operations::GitRepositoryActions(&repository)
        .cherry_pick(&commit)
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.path().join("feature.txt")).unwrap(),
        "feature\n"
    );

    crate::core::repository::operations::GitRepositoryActions(&repository)
        .revert(&commit)
        .unwrap();
    assert!(!repo.path().join("feature.txt").exists());
}

#[test]
fn rebase_moves_current_branch_onto_selected_branch() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "base.txt", "base\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(repo.path(), &["branch", "feature"]);
    test_repo::write(repo.path(), "main.txt", "main\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "main"]);
    test_repo::run(repo.path(), &["switch", "feature"]);
    test_repo::write(repo.path(), "feature.txt", "feature\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "feature"]);

    crate::core::repository::operations::GitRepositoryActions(&GitRepository::at(repo.path()))
        .rebase("main")
        .unwrap();

    let (_, _, ancestor) = GitCommand::read(
        repo.path(),
        &["merge-base", "--is-ancestor", "main", "HEAD"],
    )
    .unwrap();
    assert!(ancestor);
    assert!(repo.path().join("main.txt").exists());
    assert!(repo.path().join("feature.txt").exists());
}

#[test]
fn merge_and_fast_forward_integrate_selected_branch() {
    let merge_repo = test_repo::init();
    test_repo::write(merge_repo.path(), "base.txt", "base\n");
    test_repo::run(merge_repo.path(), &["add", "."]);
    test_repo::run(merge_repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(merge_repo.path(), &["switch", "-qc", "feature"]);
    test_repo::write(merge_repo.path(), "feature.txt", "feature\n");
    test_repo::run(merge_repo.path(), &["add", "."]);
    test_repo::run(merge_repo.path(), &["commit", "-qm", "feature"]);
    test_repo::run(merge_repo.path(), &["switch", "main"]);

    crate::core::repository::operations::GitRepositoryActions(&GitRepository::at(
        merge_repo.path(),
    ))
    .merge("feature")
    .unwrap();
    assert!(merge_repo.path().join("feature.txt").exists());

    let ff_repo = test_repo::init();
    test_repo::write(ff_repo.path(), "base.txt", "base\n");
    test_repo::run(ff_repo.path(), &["add", "."]);
    test_repo::run(ff_repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(ff_repo.path(), &["switch", "-qc", "feature"]);
    test_repo::write(ff_repo.path(), "feature.txt", "feature\n");
    test_repo::run(ff_repo.path(), &["add", "."]);
    test_repo::run(ff_repo.path(), &["commit", "-qm", "feature"]);
    let (feature_head, _, ok) = GitCommand::read(ff_repo.path(), &["rev-parse", "HEAD"]).unwrap();
    assert!(ok);
    test_repo::run(ff_repo.path(), &["switch", "main"]);

    crate::core::repository::operations::GitRepositoryActions(&GitRepository::at(ff_repo.path()))
        .fast_forward("feature")
        .unwrap();
    let (head, _, ok) = GitCommand::read(ff_repo.path(), &["rev-parse", "HEAD"]).unwrap();
    assert!(ok);
    assert_eq!(head.trim(), feature_head.trim());
}

#[test]
fn status_reports_modified_then_staged() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(repo.path(), "a.txt", "two\n");

    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .status(&file)
            .unwrap()
            .file_status,
        FileStatus::Modified
    );
    crate::core::repository::GitRepositoryOps(&repository)
        .stage(&file)
        .unwrap();
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .status(&file)
            .unwrap()
            .file_status,
        FileStatus::Staged
    );
}

#[test]
fn status_reports_nested_untracked_file() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    std::fs::create_dir(repo.path().join("nested")).unwrap();
    let file = test_repo::write(repo.path(), "nested/new.txt", "new\n");

    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .status(&file)
            .unwrap()
            .file_status,
        FileStatus::Untracked
    );
}

#[test]
fn status_batch_reports_each_requested_path() {
    let repo = test_repo::init();
    let modified = test_repo::write(repo.path(), "modified.txt", "one\n");
    let staged = test_repo::write(repo.path(), "staged.txt", "one\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(repo.path(), "modified.txt", "two\n");
    test_repo::write(repo.path(), "staged.txt", "two\n");
    test_repo::run(repo.path(), &["add", "staged.txt"]);
    let modified_path = modified.to_string_lossy().into_owned();
    let staged_path = staged.to_string_lossy().into_owned();

    let events = crate::core::repository::GitRepositoryCatalog(&GitRepository::at(repo.path()))
        .statuses(&[modified, staged])
        .unwrap();

    assert_eq!(events.len(), 2);
    assert_eq!(events[0].path, modified_path);
    assert_eq!(events[1].path, staged_path);
    assert_eq!(events[0].file_status, FileStatus::Modified);
    assert_eq!(events[1].file_status, FileStatus::Staged);
}

#[test]
fn repository_load_preserves_special_pathnames() {
    let repo = test_repo::init();
    let name = "tab\tline\nquote\"slash\\name.txt";
    test_repo::write(repo.path(), name, "new\n");

    let repository = GitRepositorySnapshot::load(repo.path()).unwrap();

    assert!(repository.files.iter().any(|entry| entry.path == name));
}

#[cfg(target_os = "linux")]
#[test]
fn non_utf8_path_round_trips_through_repository_actions() {
    let repo = test_repo::init();
    let git = GitRepository::at(repo.path());
    let raw_path = b"invalid-\x80-name.txt".to_vec();
    let file = repo.path().join(OsString::from_vec(raw_path.clone()));
    std::fs::write(&file, "one\n").unwrap();
    crate::core::repository::operations::GitRepositoryActions(&git)
        .stage(&file)
        .unwrap();
    crate::core::repository::operations::GitRepositoryActions(&git)
        .commit("initial")
        .unwrap();
    std::fs::write(&file, "two\n").unwrap();

    let repository = GitRepositorySnapshot::load(repo.path()).unwrap();
    let entry = repository
        .files
        .iter()
        .find(|entry| entry.path_bytes == raw_path)
        .unwrap();
    let request_path = RequestPath::new(&entry.path, &entry.path_bytes).resolve(repo.path());

    assert_eq!(request_path, file);
    assert!(
        !crate::core::repository::GitRepositoryOps(&git)
            .diff_lines(&request_path)
            .unwrap()
            .is_empty()
    );
    crate::core::repository::operations::GitRepositoryActions(&git)
        .stage(&request_path)
        .unwrap();
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&git)
            .status(&request_path)
            .unwrap()
            .file_status,
        FileStatus::Staged
    );
    crate::core::repository::operations::GitRepositoryActions(&git)
        .unstage(&request_path)
        .unwrap();
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&git)
            .status(&request_path)
            .unwrap()
            .file_status,
        FileStatus::Modified
    );
    crate::core::repository::operations::GitRepositoryActions(&git)
        .discard(&request_path)
        .unwrap();
    assert_eq!(std::fs::read_to_string(request_path).unwrap(), "one\n");
}

#[test]
fn background_status_does_not_refresh_index() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    let index = repo.path().join(".git/index");
    let before = std::fs::read(&index).unwrap();
    OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_times(FileTimes::new().set_modified(SystemTime::now() + Duration::from_secs(3600)))
        .unwrap();

    assert_eq!(
        crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
            .status(&file)
            .unwrap()
            .file_status,
        FileStatus::Clean
    );

    assert_eq!(std::fs::read(index).unwrap(), before);
}

#[test]
fn diff_lines_show_added_and_removed() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(repo.path(), "a.txt", "two\n");

    let lines = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .diff_lines(&file)
        .unwrap();
    assert!(lines.iter().any(|l| matches!(l.kind, DiffKind::Add)));
    assert!(lines.iter().any(|l| matches!(l.kind, DiffKind::Remove)));
}

#[test]
fn diff_lines_show_untracked_file_as_additions() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "new.txt", "one\ntwo\n");

    let lines = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .diff_lines(&file)
        .unwrap();

    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|line| line.kind == DiffKind::Add));
    assert_eq!(lines[0].new_no, Some(1));
    assert_eq!(lines[1].new_no, Some(2));
}

#[test]
fn repository_root_keeps_a_changed_nested_repository_as_the_selected_path() {
    let repo = test_repo::init();
    let nested = repo.path().join("client");
    std::fs::create_dir(&nested).unwrap();
    test_repo::run(&nested, &["init", "-q", "-b", "main"]);
    test_repo::run(&nested, &["config", "user.email", "t@example.com"]);
    test_repo::run(&nested, &["config", "user.name", "Test"]);
    test_repo::write(&nested, "a.txt", "one\n");
    test_repo::run(&nested, &["add", "a.txt"]);
    test_repo::run(&nested, &["commit", "-qm", "initial"]);
    test_repo::run(repo.path(), &["add", "client"]);
    test_repo::run(repo.path(), &["commit", "-qm", "add client"]);
    test_repo::write(&nested, "a.txt", "two\n");
    test_repo::run(&nested, &["add", "a.txt"]);
    test_repo::run(&nested, &["commit", "-qm", "advance client"]);

    let repository = GitRepository::at(repo.path());
    let lines = crate::core::repository::GitRepositoryOps(&repository)
        .diff_lines(&nested)
        .unwrap();
    assert!(!lines.is_empty());
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .status(&nested)
            .unwrap()
            .file_status,
        FileStatus::Modified
    );

    crate::core::repository::GitRepositoryOps(&repository)
        .stage(&nested)
        .unwrap();
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .status(&nested)
            .unwrap()
            .file_status,
        FileStatus::Staged
    );
}

#[test]
fn diff_lines_with_content_reads_unsaved_buffer() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\ntwo\nthree\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);

    let lines = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .diff_lines_with_content(&file, "one\nchanged\nthree\n")
        .unwrap();

    assert!(
        lines
            .iter()
            .any(|line| { matches!(line.kind, DiffKind::Remove) && line.old_no == Some(2) })
    );
    assert!(
        lines
            .iter()
            .any(|line| { matches!(line.kind, DiffKind::Add) && line.new_no == Some(2) })
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), "one\ntwo\nthree\n");
}

#[test]
fn handles_path_with_spaces_and_metachars() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let file = test_repo::write(repo.path(), "a b; rm.txt", "one\n");
    crate::core::repository::GitRepositoryOps(&repository)
        .stage(&file)
        .unwrap();
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .status(&file)
            .unwrap()
            .file_status,
        FileStatus::Staged
    );
}

#[test]
fn unstage_returns_to_modified() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(repo.path(), "a.txt", "two\n");
    crate::core::repository::GitRepositoryOps(&repository)
        .stage(&file)
        .unwrap();
    crate::core::repository::GitRepositoryOps(&repository)
        .unstage(&file)
        .unwrap();
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .status(&file)
            .unwrap()
            .file_status,
        FileStatus::Modified
    );
}

#[test]
fn discard_reverts_working_tree() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(repo.path(), "a.txt", "two\n");
    crate::core::repository::GitRepositoryOps(&repository)
        .discard(&file)
        .unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\n");
}

#[test]
fn commit_clears_staged_and_advances_head() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    crate::core::repository::GitRepositoryOps(&repository)
        .stage(&file)
        .unwrap();
    crate::core::repository::GitRepositoryOps(&repository)
        .commit("add a")
        .unwrap();
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .status(&file)
            .unwrap()
            .staged_count,
        0
    );
    let (log, _, ok) = GitCommand::run(repo.path(), &["log", "--oneline"]).unwrap();
    assert!(ok && log.contains("add a"));
}

#[test]
fn commit_with_nothing_staged_errors() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    assert!(
        crate::core::repository::GitRepositoryOps(&repository)
            .commit("noop")
            .is_err()
    );
}

#[test]
fn push_updates_bare_remote() {
    let remote = tempfile::tempdir().unwrap();
    test_repo::run(remote.path(), &["init", "-q", "--bare"]);
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    crate::core::repository::GitRepositoryOps(&repository)
        .stage(&file)
        .unwrap();
    crate::core::repository::GitRepositoryOps(&repository)
        .commit("init")
        .unwrap();
    test_repo::run(
        repo.path(),
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    test_repo::run(repo.path(), &["push", "-u", "origin", "main"]);

    test_repo::write(repo.path(), "a.txt", "two\n");
    crate::core::repository::GitRepositoryOps(&repository)
        .stage(&file)
        .unwrap();
    crate::core::repository::GitRepositoryOps(&repository)
        .commit("second")
        .unwrap();
    crate::core::repository::GitRepositoryOps(&repository)
        .push()
        .unwrap();

    let (log, _, ok) = GitCommand::run(remote.path(), &["log", "--oneline", "main"]).unwrap();
    assert!(ok && log.contains("second"));
}

#[test]
fn apply_hunk_accept_stages_then_reject_reverts() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let file = test_repo::write(
        repo.path(),
        "a.txt",
        "l1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nl10\n",
    );
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(
        repo.path(),
        "a.txt",
        "L1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nL10\n",
    );

    crate::core::repository::GitRepositoryOps(&repository)
        .apply_hunk(&file, 0, true)
        .unwrap();
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .status(&file)
            .unwrap()
            .file_status,
        FileStatus::StagedModified
    );

    crate::core::repository::GitRepositoryOps(&repository)
        .apply_hunk(&file, 0, false)
        .unwrap();
    let content = std::fs::read_to_string(&file).unwrap();
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.first().copied(), Some("L1"));
    assert_eq!(lines.last().copied(), Some("l10"));
}

#[test]
fn diff_lines_marks_accepted_hunk_staged_unstaged_remains() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let body = "l1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nl10\nl11\nl12\n";
    let file = test_repo::write(repo.path(), "a.txt", body);
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(
        repo.path(),
        "a.txt",
        "L1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nl10\nl11\nL12\n",
    );

    crate::core::repository::GitRepositoryOps(&repository)
        .apply_hunk(&file, 0, true)
        .unwrap();
    let lines = crate::core::repository::GitRepositoryOps(&repository)
        .diff_lines(&file)
        .unwrap();
    assert!(lines.iter().any(|l| matches!(l.kind, DiffKind::Staged)));
    assert!(
        lines
            .iter()
            .any(|l| matches!(l.kind, DiffKind::Add | DiffKind::Remove))
    );
}

#[test]
fn close_changes_are_independent_hunks() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let file = test_repo::write(repo.path(), "a.txt", "l1\nl2\nl3\nl4\nl5\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(repo.path(), "a.txt", "X1\nl2\nX3\nl4\nl5\n");

    let hunks: HashSet<u32> = crate::core::repository::GitRepositoryOps(&repository)
        .diff_lines(&file)
        .unwrap()
        .iter()
        .filter_map(|l| l.hunk)
        .collect();
    assert_eq!(hunks.len(), 2, "expected 2 separate hunks, got {hunks:?}");

    crate::core::repository::GitRepositoryOps(&repository)
        .apply_hunk(&file, 0, true)
        .unwrap();
    let removes: Vec<_> = crate::core::repository::GitRepositoryOps(&repository)
        .diff_lines(&file)
        .unwrap()
        .into_iter()
        .filter(|l| matches!(l.kind, DiffKind::Remove))
        .collect();
    assert_eq!(removes.len(), 1);
    assert_eq!(removes[0].old_no, Some(3));
}

#[test]
fn deny_hunk_restores_line_and_clears_its_highlight() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let filler = "    f();\n".repeat(10);
    let head = format!("fn greet() {{\n    a();\n}}\n{filler}fn main() {{\n    done();\n}}\n");
    let file = test_repo::write(repo.path(), "a.rs", &head);
    test_repo::run(repo.path(), &["add", "a.rs"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    let work = format!("fn greet() {{\n    B();\n}}\n{filler}fn main() {{\n}}\n");
    test_repo::write(repo.path(), "a.rs", &work);

    crate::core::repository::GitRepositoryOps(&repository)
        .apply_hunk(&file, 1, false)
        .unwrap();

    assert!(std::fs::read_to_string(&file).unwrap().contains("done();"));
    let after = crate::core::repository::GitRepositoryOps(&repository)
        .diff_lines(&file)
        .unwrap();
    let removes: Vec<_> = after
        .iter()
        .filter(|l| matches!(l.kind, DiffKind::Remove))
        .collect();
    assert_eq!(removes.len(), 1);
    assert_eq!(removes[0].old_no, Some(2));
}

#[test]
fn diff_lines_fully_staged_shows_code_without_signs() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let body = "l1\nl2\nl3\nl4\nl5\n";
    let file = test_repo::write(repo.path(), "a.txt", body);
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(repo.path(), "a.txt", "L1\nl2\nl3\nl4\nl5\n");
    crate::core::repository::GitRepositoryOps(&repository)
        .stage(&file)
        .unwrap();

    let lines = crate::core::repository::GitRepositoryOps(&repository)
        .diff_lines(&file)
        .unwrap();
    assert_eq!(lines.len(), 5);
    assert!(lines.iter().any(|l| matches!(l.kind, DiffKind::Staged)));
    assert!(
        !lines
            .iter()
            .any(|l| matches!(l.kind, DiffKind::Add | DiffKind::Remove))
    );
}

#[test]
fn file_diff_windows_defer_highlighting_and_preserve_staged_hunks_and_line_numbers() {
    for staged_only in [false, true] {
        let repo = test_repo::init();
        let repository = GitRepository::at(repo.path());
        let body = "line\n".repeat(2_000);
        let file = test_repo::write(repo.path(), "large.txt", &body);
        test_repo::run(repo.path(), &["add", "large.txt"]);
        test_repo::run(repo.path(), &["commit", "-qm", "initial"]);
        let changed = format!("changed\n{}", "line\n".repeat(1_999));
        test_repo::write(repo.path(), "large.txt", &changed);
        if staged_only {
            crate::core::repository::GitRepositoryOps(&repository)
                .stage(&file)
                .unwrap();
        }
        let source = crate::core::repository::GitRepositoryOps(&repository)
            .diff_source(&file)
            .unwrap();

        assert_eq!(source.take_highlighted_lines(), 0);
        let (total, initial) = source.window(&repository, 0, 8).unwrap();
        assert_eq!(initial.len(), 8);
        assert!(source.take_highlighted_lines() <= 8);
        if staged_only {
            assert_eq!(initial[0].kind, DiffKind::Staged);
            assert_eq!((initial[0].old_no, initial[0].new_no), (Some(1), Some(1)));
            assert!(initial.iter().all(|line| line.hunk.is_none()));
        } else {
            assert_eq!(initial[0].kind, DiffKind::Remove);
            assert_eq!((initial[0].old_no, initial[0].new_no), (Some(1), None));
            assert_eq!(initial[0].hunk, Some(0));
            assert_eq!(initial[1].kind, DiffKind::Add);
            assert_eq!((initial[1].old_no, initial[1].new_no), (None, Some(1)));
            assert_eq!(initial[1].hunk, Some(0));
        }
        let (_, tail) = source.window(&repository, total - 1, 1).unwrap();
        assert_eq!((tail[0].old_no, tail[0].new_no), (Some(2_000), Some(2_000)));
        let text: String = tail[0]
            .spans
            .iter()
            .map(|span| span.text.as_str())
            .collect();
        assert_eq!(text, "line");
    }
}

#[test]
fn staged_deletion_uses_the_git_diff_without_a_working_tree_file() {
    let repo = test_repo::init();
    let repository = GitRepository::at(repo.path());
    let file = test_repo::write(repo.path(), "deleted.txt", "one\ntwo\n");
    test_repo::run(repo.path(), &["add", "deleted.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    std::fs::remove_file(&file).unwrap();
    test_repo::run(repo.path(), &["add", "-u"]);

    let lines = crate::core::repository::GitRepositoryOps(&repository)
        .diff_lines(&file)
        .unwrap();

    assert!(
        lines
            .iter()
            .any(|line| matches!(line.kind, DiffKind::Remove))
    );
}

#[test]
fn discard_uses_literal_pathspecs_for_bracketed_paths() {
    let repo = test_repo::init();
    std::fs::create_dir_all(repo.path().join("app/users/[id]")).unwrap();
    std::fs::create_dir_all(repo.path().join("app/users/i")).unwrap();
    let bracketed = test_repo::write(repo.path(), "app/users/[id]/page.tsx", "base\n");
    let sibling = test_repo::write(repo.path(), "app/users/i/page.tsx", "sibling-base\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(repo.path(), "app/users/[id]/page.tsx", "changed\n");
    test_repo::write(repo.path(), "app/users/i/page.tsx", "sibling-changed\n");

    let repository = GitRepository::at(repo.path());
    crate::core::repository::GitRepositoryOps(&repository)
        .discard(&bracketed)
        .unwrap();

    assert_eq!(std::fs::read_to_string(&bracketed).unwrap(), "base\n");
    assert_eq!(
        std::fs::read_to_string(&sibling).unwrap(),
        "sibling-changed\n"
    );
}

#[test]
fn unstage_succeeds_on_unborn_head() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "new.txt", "hello\n");
    let repository = GitRepository::at(repo.path());
    crate::core::repository::GitRepositoryOps(&repository)
        .stage(&file)
        .unwrap();
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .status(&file)
            .unwrap()
            .staged_count,
        1
    );

    crate::core::repository::GitRepositoryOps(&repository)
        .unstage(&file)
        .unwrap();

    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .status(&file)
            .unwrap()
            .staged_count,
        0
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello\n");
}
