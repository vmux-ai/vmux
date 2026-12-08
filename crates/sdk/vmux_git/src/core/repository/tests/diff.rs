use std::collections::HashSet;
use std::ffi::OsStr;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::core::worktree::{CheckoutInfo, SubmoduleCheckout};
use crate::event::{DiffKind, DiffLine, FileStatus, GitPathChange, GitRepositorySnapshot};

use super::super::{GitBranchFileEntries, GitCommand, GitRepository, test_repo};

#[test]
fn git_command_scrubs_all_local_env_vars() {
    let cmd = GitCommand::command(Path::new("."));
    let removed: HashSet<&OsStr> = cmd
        .get_envs()
        .filter(|(_, v)| v.is_none())
        .map(|(k, _)| k)
        .collect();
    let vars = GitCommand::local_env_vars();
    assert!(!vars.is_empty(), "local_env_vars must not be empty");
    for var in vars {
        assert!(
            removed.contains(OsStr::new(var.as_str())),
            "git_command must scrub {var} so ambient GIT_* cannot redirect the repository"
        );
    }
    for key in [
        "GIT_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_CONFIG",
    ] {
        assert!(
            vars.iter().any(|v| v == key),
            "{key} must appear in git's local-env-vars"
        );
    }
}

#[test]
fn excessive_git_output_is_terminated_at_the_shared_limit() {
    let repo = test_repo::init();
    let alias = "alias.vmux-flood=!yes x | head -c 40000000";
    let started = Instant::now();

    let error = GitCommand::run(repo.path(), &["-c", alias, "vmux-flood"]).unwrap_err();

    assert_eq!(error.0, "git command output exceeded 32 MiB");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn repo_root_resolves_toplevel() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "hi");
    let repository = GitRepository::discover(&file).unwrap();
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .path()
            .canonicalize()
            .unwrap(),
        repo.path().canonicalize().unwrap()
    );
}

#[test]
fn repo_root_errors_outside_repo() {
    let dir = tempfile::tempdir().unwrap();
    let file = test_repo::write(dir.path(), "loose.txt", "x");
    assert!(GitRepository::discover(&file).is_err());
}

#[test]
fn detects_repository_marker_in_ancestor() {
    let repo = test_repo::init();
    let nested = repo.path().join("notes/projects");
    std::fs::create_dir_all(&nested).unwrap();
    let file = test_repo::write(&nested, "plan.md", "# Plan");
    assert!(crate::core::repository::GitRepositoryOps::has_repository(
        &file
    ));

    let outside = tempfile::tempdir().unwrap();
    assert!(!crate::core::repository::GitRepositoryOps::has_repository(
        &outside.path().join("note.md")
    ));
}

#[test]
fn dirty_set_lists_modified_and_untracked_not_clean() {
    let repo = test_repo::init();
    let _clean = test_repo::write(repo.path(), "clean.txt", "x\n");
    let modified = test_repo::write(repo.path(), "mod.txt", "one\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(repo.path(), "mod.txt", "two\n");
    test_repo::write(repo.path(), "new.txt", "n\n");

    let repository = GitRepository::discover(&modified).unwrap();
    let set = crate::core::repository::GitRepositoryOps(&repository)
        .dirty_paths()
        .unwrap();
    assert_eq!(
        crate::core::repository::GitRepositoryOps(&repository)
            .path()
            .canonicalize()
            .unwrap(),
        repo.path().canonicalize().unwrap()
    );
    assert!(set.contains("mod.txt"));
    assert!(set.contains("new.txt"));
    assert!(!set.contains("clean.txt"));
}

#[test]
fn ignored_watch_paths_do_not_refresh_the_repository() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), ".gitignore", "target/\n");
    std::fs::create_dir_all(repo.path().join("target")).unwrap();
    std::fs::create_dir_all(repo.path().join("src")).unwrap();
    let ignored = test_repo::write(repo.path(), "target/out.bin", "generated");
    let source = test_repo::write(repo.path(), "src/lib.rs", "fn main() {}\n");
    let repository = GitRepository::at(repo.path());

    assert!(
        !crate::core::repository::GitRepositoryIgnore(&repository)
            .has_unignored_changes([ignored.as_path()])
    );
    assert!(
        crate::core::repository::GitRepositoryIgnore(&repository)
            .has_unignored_changes([source.as_path()])
    );
}

#[test]
fn ignored_watch_path_batches_larger_than_pipe_capacity_complete() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), ".gitignore", "target/\n");
    let paths = (0..20_000)
        .map(|index| repo.path().join(format!("target/generated-{index:05}.bin")))
        .collect::<Vec<_>>();
    let repository = GitRepository::at(repo.path());

    assert!(
        !crate::core::repository::GitRepositoryIgnore(&repository)
            .has_unignored_changes(paths.iter().map(PathBuf::as_path))
    );
}

#[test]
fn tracked_paths_remain_relevant_when_an_ignore_pattern_matches() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), ".gitignore", "target/\n");
    std::fs::create_dir_all(repo.path().join("target")).unwrap();
    let tracked = test_repo::write(repo.path(), "target/tracked.txt", "one\n");
    test_repo::run(repo.path(), &["add", "-f", "target/tracked.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "tracked"]);
    test_repo::write(repo.path(), "target/tracked.txt", "two\n");
    let repository = GitRepository::at(repo.path());

    assert!(
        crate::core::repository::GitRepositoryIgnore(&repository)
            .has_unignored_changes([tracked.as_path()])
    );
}

#[test]
fn repository_loads_changes_history_and_branches() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "tracked.txt", "one\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "initial"]);
    test_repo::run(repo.path(), &["branch", "feature"]);
    test_repo::run(repo.path(), &["tag", "v1.0.0"]);
    test_repo::run(
        repo.path(),
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    test_repo::write(repo.path(), "tracked.txt", "two\n");
    test_repo::write(repo.path(), "untracked.txt", "new\n");

    let repository = GitRepositorySnapshot::load(repo.path()).unwrap();

    assert_eq!(repository.branch, "main");
    assert!(!repository.is_worktree);
    assert!(
        repository
            .files
            .iter()
            .any(|entry| entry.path == "tracked.txt" && entry.unstaged)
    );
    assert!(
        repository
            .files
            .iter()
            .any(|entry| entry.path == "untracked.txt" && entry.status == FileStatus::Untracked)
    );
    assert_eq!(repository.commits[0].summary, "initial");
    assert!(
        repository
            .branches
            .iter()
            .any(|branch| branch.name == "main" && branch.current)
    );
    assert!(
        repository
            .branches
            .iter()
            .any(|branch| branch.name == "feature")
    );
    assert!(
        repository
            .remote_branches
            .iter()
            .any(|branch| branch.name == "origin/main")
    );
    assert!(repository.tags.iter().any(|tag| tag.name == "v1.0.0"));
    assert!(repository.stashes.is_empty());
}

#[test]
fn repository_snapshot_names_the_project_and_reports_worktree_changes() {
    let origin = tempfile::tempdir().unwrap();
    test_repo::run(origin.path(), &["init", "-q", "--bare"]);
    let repo = test_repo::init();
    test_repo::write(repo.path(), "tracked.txt", "one\n");
    test_repo::run(repo.path(), &["add", "tracked.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "initial"]);
    test_repo::run(
        repo.path(),
        &["remote", "add", "origin", origin.path().to_str().unwrap()],
    );
    let worktree = repo.path().join(".worktrees/feature");
    CheckoutInfo::try_from(repo.path())
        .unwrap()
        .add_worktree(&worktree, "feature", "main")
        .unwrap();
    test_repo::write(&worktree, "tracked.txt", "one\ntwo\n");

    let repository = GitRepositorySnapshot::load(&worktree).unwrap();
    let branch = repository
        .branches
        .iter()
        .find(|branch| branch.name == "feature")
        .unwrap();

    assert_eq!(
        repository.repo_name,
        origin.path().file_name().unwrap().to_string_lossy()
    );
    assert!(repository.is_worktree);
    assert_eq!(branch.changed_files, 1);
    assert_eq!(branch.insertions, 1);
    assert_eq!(branch.deletions, 0);
}

#[test]
fn commit_diff_lines_separate_files_in_the_selected_commit() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::write(repo.path(), "b.txt", "two\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "initial"]);

    let lines = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .commit_diff_lines("HEAD")
        .unwrap();
    let files = lines
        .iter()
        .filter(|line| matches!(line.kind, DiffKind::Hunk))
        .filter_map(|line| line.spans.first())
        .map(|span| span.text.as_str())
        .filter(|text| !text.starts_with("@@"))
        .collect::<Vec<_>>();

    assert_eq!(files, vec!["a.txt", "b.txt"]);
    assert!(lines.iter().any(|line| line.kind == DiffKind::Add));
}

#[test]
fn commit_diff_lines_use_each_files_syntax() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "lib.rs", "pub fn answer() -> u32 { 42 }\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "initial"]);

    let lines = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .commit_diff_lines("HEAD")
        .unwrap();
    let colors = lines
        .iter()
        .filter(|line| !matches!(line.kind, DiffKind::Hunk))
        .flat_map(|line| line.spans.iter().map(|span| span.dark_fg))
        .collect::<HashSet<_>>();

    assert!(
        colors.len() > 1,
        "Rust commit diff should be syntax highlighted"
    );
}

#[test]
fn diff_window_uses_the_file_selected_before_its_first_visible_line() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "a.txt", "plain\n");
    test_repo::write(repo.path(), "lib.rs", "pub fn answer() -> u32 { 42 }\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "initial"]);
    let repository = GitRepository::at(repo.path());
    let source = crate::core::repository::GitRepositoryOps(&repository)
        .commit_diff_source("HEAD")
        .unwrap();
    let (_, all) = source.window(&repository, 0, u32::MAX).unwrap();
    let header = all
        .iter()
        .position(|line| line.spans.first().is_some_and(|span| span.text == "lib.rs"))
        .unwrap();
    let first_code = all[header..]
        .iter()
        .position(|line| line.kind == DiffKind::Add)
        .map(|offset| header + offset)
        .unwrap();

    let (_, lines) = source.window(&repository, first_code as u32, 1).unwrap();
    let colors = lines[0]
        .spans
        .iter()
        .map(|span| span.dark_fg)
        .collect::<HashSet<_>>();

    assert!(colors.len() > 1);
}

#[test]
fn commit_diff_rejects_git_options_as_revisions() {
    let repo = test_repo::init();

    let error = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .commit_diff_lines("--output=/tmp/vmux-git-injected")
        .unwrap_err();

    assert_eq!(error.0, "invalid Git revision");
}

#[test]
fn branch_diff_lines_include_every_commit_since_the_base_branch() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "base.txt", "base\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(repo.path(), &["switch", "-qc", "feature"]);
    test_repo::write(repo.path(), "first.txt", "first\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "first"]);
    test_repo::write(repo.path(), "second.txt", "second\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "second"]);

    test_repo::run(repo.path(), &["switch", "-q", "main"]);

    let lines = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .branch_diff_lines("feature")
        .unwrap();
    let files = lines
        .iter()
        .filter(|line| matches!(line.kind, DiffKind::Hunk))
        .filter_map(|line| line.spans.first())
        .map(|span| span.text.as_str())
        .filter(|text| !text.starts_with("@@"))
        .collect::<Vec<_>>();

    assert_eq!(files, vec!["first.txt", "second.txt"]);
}

#[test]
fn branch_file_pages_report_total_and_only_return_the_requested_page() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "base.txt", "base\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(repo.path(), &["switch", "-qc", "feature"]);
    for name in ["a.txt", "b.txt", "c.txt"] {
        test_repo::write(repo.path(), name, name);
    }
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "files"]);

    let repository = GitRepository::at(repo.path());
    let catalog = crate::core::repository::GitRepositoryOps(&repository)
        .branch_files_catalog("feature")
        .unwrap();
    let first = catalog.page(0, 2);
    let second = catalog.page(2, 2);

    assert_eq!(first.total, 3);
    assert_eq!(first.files.len(), 2);
    assert!(first.has_more);
    assert_eq!(second.total, 3);
    assert_eq!(second.files.len(), 1);
    assert!(!second.has_more);
    assert_eq!(second.files[0].path, "c.txt");
}

#[test]
fn branch_diff_page_loads_only_requested_files() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "base.txt", "base\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(repo.path(), &["switch", "-qc", "feature"]);
    test_repo::write(repo.path(), "first.txt", "first\n");
    test_repo::write(repo.path(), "second.txt", "second\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "files"]);

    let lines = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .branch_diff_lines_for_paths("feature", &[b"second.txt".to_vec()])
        .unwrap();
    let files = lines
        .iter()
        .filter_map(DiffLine::file_path)
        .collect::<Vec<_>>();

    assert_eq!(files, ["second.txt"]);
}

#[test]
fn branch_diff_paths_are_literal_git_pathspecs() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "base.txt", "base\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(repo.path(), &["switch", "-qc", "feature"]);
    test_repo::write(repo.path(), ":(glob)**", "literal\n");
    test_repo::write(repo.path(), "other.txt", "other\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "files"]);
    test_repo::run(repo.path(), &["switch", "-q", "main"]);

    let lines = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .branch_diff_lines_for_paths("feature", &[b":(glob)**".to_vec()])
        .unwrap();
    let files = lines
        .iter()
        .filter_map(DiffLine::file_path)
        .collect::<Vec<_>>();

    assert_eq!(files, [":(glob)**"]);
}

#[test]
fn current_branch_diff_page_includes_untracked_file() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "base.txt", "base\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(repo.path(), &["switch", "-qc", "feature"]);
    test_repo::write(repo.path(), "new.txt", "new\n");

    let lines = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .branch_diff_lines_for_paths("feature", &[b"new.txt".to_vec()])
        .unwrap();

    assert_eq!(lines.first().and_then(DiffLine::file_path), Some("new.txt"));
    assert!(lines.iter().any(|line| matches!(line.kind, DiffKind::Add)));
}

#[test]
#[cfg(unix)]
fn current_branch_diff_rejects_untracked_symlink() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "base.txt", "base\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(repo.path(), &["switch", "-qc", "feature"]);
    let secret = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(secret.path(), "private").unwrap();
    symlink(secret.path(), repo.path().join("linked.txt")).unwrap();

    let error = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .branch_diff_lines_for_paths("feature", &[b"linked.txt".to_vec()])
        .unwrap_err();

    assert!(error.0.contains("regular files"));
    assert!(!error.0.contains("private"));
}

#[test]
fn current_branch_diff_describes_oversized_untracked_file_without_reading_it() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "base.txt", "base\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(repo.path(), &["switch", "-qc", "feature"]);
    let file = std::fs::File::create(repo.path().join("large.bin")).unwrap();
    file.set_len(GitCommand::MAX_DIFF_FILE_BYTES + 1).unwrap();

    let lines = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .branch_diff_lines_for_paths("feature", &[b"large.bin".to_vec()])
        .unwrap();
    let text = lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.text.as_str())
        .collect::<String>();

    assert!(text.contains("Preview unavailable"));
    assert!(text.contains("large.bin"));
}

#[test]
fn branch_file_entries_preserve_rename_paths() {
    let entries =
        GitBranchFileEntries::parse(b"R100\0src/old.rs\0src/new.rs\0", Path::new("client"));

    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].change, GitPathChange::Renamed);
    assert_eq!(entries[0].path, "client/src/new.rs");
    assert_eq!(
        entries[0].previous_path.as_deref(),
        Some("client/src/old.rs")
    );
}

#[test]
fn current_branch_diff_includes_uncommitted_work() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "tracked.txt", "base\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "base"]);
    test_repo::run(repo.path(), &["switch", "-qc", "feature"]);
    test_repo::write(repo.path(), "tracked.txt", "branch\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "branch"]);
    test_repo::write(repo.path(), "tracked.txt", "working\n");

    let lines = crate::core::repository::GitRepositoryOps(&GitRepository::at(repo.path()))
        .branch_diff_lines("feature")
        .unwrap();
    let text = lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.text.as_str())
        .collect::<String>();

    assert!(text.contains("working"));
}

#[test]
fn uninitialized_submodules_do_not_recurse_into_the_parent_branch() {
    let child = test_repo::init();
    test_repo::write(child.path(), "inside.rs", "fn base() {}\n");
    test_repo::run(child.path(), &["add", "."]);
    test_repo::run(child.path(), &["commit", "-qm", "base"]);
    let parent = test_repo::init();
    test_repo::run(
        parent.path(),
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            child.path().to_str().unwrap(),
            "client",
        ],
    );
    test_repo::run(parent.path(), &["commit", "-qam", "submodule"]);
    let linked = tempfile::tempdir().unwrap();
    let checkout = linked.path().join("feature");
    CheckoutInfo::try_from(parent.path())
        .unwrap()
        .add_worktree(&checkout, "feature", "main")
        .unwrap();
    assert!(checkout.join("client").is_dir());
    assert!(SubmoduleCheckout::list(&checkout).is_empty());
    test_repo::write(&checkout, "root.txt", "working change\n");
    let catalog = crate::core::repository::GitRepositoryOps(&GitRepository::at(&checkout))
        .branch_files_catalog("feature")
        .unwrap();
    let files = catalog.page(0, 80).files;
    assert!(files.iter().any(|file| file.path == "root.txt"));
    assert!(files.iter().all(|file| !file.path.starts_with("client/")));
}

#[test]
fn current_branch_diff_expands_submodule_branch_changes() {
    let child = test_repo::init();
    test_repo::write(child.path(), "inside.rs", "fn old() {}\n");
    test_repo::write(child.path(), "other.rs", "fn before() {}\n");
    test_repo::run(child.path(), &["add", "."]);
    test_repo::run(child.path(), &["commit", "-qm", "base"]);

    let parent = test_repo::init();
    test_repo::run(
        parent.path(),
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            child.path().to_str().unwrap(),
            "client",
        ],
    );
    test_repo::run(parent.path(), &["commit", "-qam", "base"]);
    test_repo::run(parent.path(), &["switch", "-qc", "feature"]);

    let checkout = parent.path().join("client");
    test_repo::run(&checkout, &["config", "user.email", "t@example.com"]);
    test_repo::run(&checkout, &["config", "user.name", "Test"]);
    test_repo::run(&checkout, &["switch", "-qc", "feature"]);
    test_repo::write(&checkout, "inside.rs", "fn new() {}\n");
    test_repo::write(&checkout, "other.rs", "fn after() {}\n");
    test_repo::run(&checkout, &["add", "."]);
    test_repo::run(&checkout, &["commit", "-qm", "feature"]);

    let repository = GitRepository::at(parent.path());
    let branch_lines = crate::core::repository::GitRepositoryOps(&repository)
        .branch_diff_lines("feature")
        .unwrap();
    let branch_files = crate::core::repository::GitRepositoryOps(&repository)
        .branch_files_catalog("feature")
        .unwrap()
        .page(0, 80);
    let file_source = crate::core::repository::GitRepositoryOps(&repository)
        .diff_source(&checkout)
        .unwrap();
    assert_eq!(file_source.take_highlighted_lines(), 0);
    let (_, initial) = file_source.window(&repository, 0, 3).unwrap();
    assert_eq!(initial.len(), 3);
    assert!(file_source.take_highlighted_lines() <= 3);
    let (_, file_lines) = file_source.window(&repository, 0, u32::MAX).unwrap();
    let snapshot = GitRepositorySnapshot::load(parent.path()).unwrap();
    let branch = snapshot
        .branches
        .iter()
        .find(|branch| branch.name == "feature")
        .unwrap();
    let files = branch_lines
        .iter()
        .filter(|line| matches!(line.kind, DiffKind::Hunk))
        .filter_map(|line| line.spans.first())
        .map(|span| span.text.as_str())
        .filter(|text| !text.starts_with("@@"))
        .collect::<Vec<_>>();
    let file_text = file_lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.text.as_str())
        .collect::<String>();

    assert_eq!(files, ["client/inside.rs", "client/other.rs"]);
    assert_eq!(
        branch_files
            .files
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        ["client/inside.rs", "client/other.rs"]
    );
    assert!(file_text.contains("fn old() {}"));
    assert!(file_text.contains("fn new() {}"));
    assert!(!file_text.contains("Subproject commit"));
    assert_eq!(branch.changed_files, 2);
    assert_eq!(branch.insertions, 2);
    assert_eq!(branch.deletions, 2);
}

#[test]
fn selected_worktree_branch_expands_its_submodule_changes() {
    let child = test_repo::init();
    test_repo::write(child.path(), "inside.rs", "fn old() {}\n");
    test_repo::write(child.path(), "other.rs", "fn before() {}\n");
    test_repo::run(child.path(), &["add", "."]);
    test_repo::run(child.path(), &["commit", "-qm", "base"]);

    let parent = test_repo::init();
    test_repo::run(
        parent.path(),
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            child.path().to_str().unwrap(),
            "client",
        ],
    );
    test_repo::run(parent.path(), &["commit", "-qam", "base"]);

    let worktrees = tempfile::tempdir().unwrap();
    let feature = worktrees.path().join("feature");
    test_repo::run(
        parent.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature",
            feature.to_str().unwrap(),
        ],
    );
    test_repo::run(
        &feature,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "--init",
            "-q",
        ],
    );

    let checkout = feature.join("client");
    test_repo::run(&checkout, &["config", "user.email", "t@example.com"]);
    test_repo::run(&checkout, &["config", "user.name", "Test"]);
    test_repo::run(&checkout, &["switch", "-qc", "feature"]);
    test_repo::write(&checkout, "inside.rs", "fn new() {}\n");
    test_repo::write(&checkout, "other.rs", "fn after() {}\n");
    test_repo::run(&checkout, &["add", "."]);
    test_repo::run(&checkout, &["commit", "-qm", "feature"]);

    let repository = GitRepository::at(parent.path());
    let branch_files = crate::core::repository::GitRepositoryOps(&repository)
        .branch_files_catalog("feature")
        .unwrap()
        .page(0, 80);
    let lines = crate::core::repository::GitRepositoryOps(&repository)
        .branch_diff_lines_for_paths("feature", &[b"client/inside.rs".to_vec()])
        .unwrap();
    let text = lines
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.text.as_str())
        .collect::<String>();

    assert_eq!(
        branch_files
            .files
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        ["client/inside.rs", "client/other.rs"]
    );
    assert!(text.contains("fn old() {}"));
    assert!(text.contains("fn new() {}"));
}

#[test]
fn diff_preserves_double_dash_and_double_plus_lines_in_hunks() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "query.sql", "-- old comment\nselect 1;\n");
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    test_repo::write(repo.path(), "query.sql", "++ new line\nselect 1;\n");

    let repository = GitRepository::at(repo.path());
    let lines = crate::core::repository::GitRepositoryOps(&repository)
        .diff_lines(&file)
        .unwrap();
    let removed = lines
        .iter()
        .find(|line| line.kind == DiffKind::Remove)
        .expect("removed -- line must not be dropped");
    let added = lines
        .iter()
        .find(|line| line.kind == DiffKind::Add)
        .expect("added ++ line must not be dropped");

    let removed_text: String = removed
        .spans
        .iter()
        .map(|span| span.text.as_str())
        .collect();
    let added_text: String = added.spans.iter().map(|span| span.text.as_str()).collect();
    assert_eq!(removed.old_no, Some(1));
    assert_eq!(removed_text, "-- old comment");
    assert_eq!(added.new_no, Some(1));
    assert_eq!(added_text, "++ new line");
}

#[test]
fn diff_handles_non_utf8_file_contents_and_non_ascii_names() {
    let repo = test_repo::init();
    let non_utf8 = repo.path().join("café.txt");
    std::fs::write(&non_utf8, b"before \xff\xfe\n").unwrap();
    test_repo::run(repo.path(), &["add", "."]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    std::fs::write(&non_utf8, b"after \xff\xfe\n").unwrap();

    let repository = GitRepository::at(repo.path());
    let lines = crate::core::repository::GitRepositoryOps(&repository)
        .diff_lines(&non_utf8)
        .unwrap();

    assert!(lines.iter().any(|line| line.kind == DiffKind::Remove));
    assert!(lines.iter().any(|line| line.kind == DiffKind::Add));
}
