use std::fs;
#[cfg(unix)]
use std::fs::OpenOptions;
#[cfg(unix)]
use std::os::fd::AsRawFd;

use super::*;
use crate::core::command::CommandText;
use crate::core::repository::test_repo;

fn commit_initial(repo: &Path) {
    test_repo::write(repo, "seed.txt", "seed\n");
    test_repo::run(repo, &["add", "seed.txt"]);
    test_repo::run(repo, &["commit", "-qm", "init"]);
}

#[test]
fn a_remote_url_names_its_repository_however_it_is_spelled() {
    for url in [
        "https://github.com/vmux-ai/vmux.git",
        "https://github.com/vmux-ai/vmux",
        "git@github.com:vmux-ai/vmux.git",
        "ssh://git@github.com/vmux-ai/vmux.git",
        "/Users/me/checkouts/vmux",
        "/Users/me/checkouts/vmux/",
    ] {
        assert_eq!(
            RepoInfo::name_from_remote(url).as_deref(),
            Some("vmux"),
            "`{url}` should name `vmux`"
        );
    }
}

#[test]
fn a_worktree_is_named_for_its_repository_not_its_directory() {
    let origin = tempfile::tempdir().unwrap();
    test_repo::run(origin.path(), &["init", "-q", "--bare"]);
    let repo = test_repo::init();
    commit_initial(repo.path());
    test_repo::run(
        repo.path(),
        &["remote", "add", "origin", origin.path().to_str().unwrap()],
    );

    let checkout = repo.path().join("wt");
    let repo_checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&repo_checkout, checkout.as_path(), "feature", "HEAD")).unwrap();
    let info = RepoInfo::try_from(checkout.as_path()).unwrap();

    assert_eq!(info.branch, "feature");
    assert_eq!(
        info.name,
        origin.path().file_name().unwrap().to_string_lossy(),
        "the name must follow `origin`, not the `wt` directory the worktree sits in"
    );
}

#[test]
fn add_creates_worktree_on_new_branch_and_lists_it() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");

    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    let info = WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    assert_eq!(info.branch, "vmux/feat");
    assert!(wt.is_dir(), "worktree checkout created");

    let listed = Vec::<PathBuf>::try_from(&checkout).unwrap();
    assert!(
        listed
            .iter()
            .any(|p| p.canonicalize().ok() == wt.canonicalize().ok()),
        "worktree appears in list: {listed:?}"
    );
    let (base, _, ok) = CommandText::try_from((
        repo.path(),
        ["config", "--get", "branch.vmux/feat.vmux-base"].as_slice(),
    ))
    .unwrap()
    .0;
    assert!(ok);
    assert_eq!(base.trim(), "main");
}

#[test]
fn base_ref_defaults_to_main_without_configuration() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    test_repo::run(repo.path(), &["checkout", "-qb", "parent"]);
    test_repo::write(repo.path(), "parent.txt", "parent\n");
    test_repo::run(repo.path(), &["add", "parent.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "parent"]);
    test_repo::run(repo.path(), &["checkout", "-qb", "child"]);
    test_repo::write(repo.path(), "child.txt", "child\n");
    test_repo::run(repo.path(), &["add", "child.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "child"]);

    let base = BaseRef::try_from(repo.path()).unwrap();

    assert_eq!(String::from(&base), "main");
}

#[test]
fn remove_deletes_worktree_and_branch() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();

    checkout.remove_worktree(&wt, "vmux/feat", false).unwrap();
    assert!(!wt.exists(), "worktree checkout removed");
    let listed = Vec::<PathBuf>::try_from(&checkout).unwrap();
    assert!(
        !listed
            .iter()
            .any(|p| p.canonicalize().ok() == wt.canonicalize().ok())
    );
    let (_, _, branch_exists) = CommandText::try_from((
        repo.path(),
        ["rev-parse", "--verify", "-q", "vmux/feat"].as_slice(),
    ))
    .unwrap()
    .0;
    assert!(!branch_exists, "branch deleted");
}

#[test]
fn discard_preserves_a_dirty_worktree() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    test_repo::write(&wt, "dirty.txt", "keep\n");

    let error = checkout
        .discard_worktree(&wt, "vmux/feat", false)
        .unwrap_err();

    assert!(!error.0.is_empty());
    assert!(wt.join("dirty.txt").is_file());
    assert_eq!(
        String::try_from(&CheckoutInfo::try_from(wt.as_path()).unwrap()).unwrap(),
        "vmux/feat"
    );
}

#[test]
fn discard_preserves_ignored_files() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    test_repo::write(repo.path(), ".gitignore", ".cache/\n");
    test_repo::run(repo.path(), &["add", ".gitignore"]);
    test_repo::run(repo.path(), &["commit", "-qm", "ignore cache"]);
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    fs::create_dir_all(wt.join(".cache")).unwrap();
    test_repo::write(&wt, ".cache/secret.txt", "keep\n");

    let error = checkout
        .discard_worktree(&wt, "vmux/feat", false)
        .unwrap_err();

    assert!(!error.0.is_empty());
    assert!(wt.join(".cache/secret.txt").is_file());
}

#[test]
fn discard_rejects_a_repurposed_worktree() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    test_repo::run(&wt, &["checkout", "-qb", "replacement"]);

    let error = checkout
        .discard_worktree(&wt, "vmux/feat", false)
        .unwrap_err();

    assert!(error.0.contains("branch changed"));
    assert!(wt.is_dir());
    assert_eq!(
        String::try_from(&CheckoutInfo::try_from(wt.as_path()).unwrap()).unwrap(),
        "replacement"
    );
}

#[test]
fn discard_rejects_a_detached_worktree() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    test_repo::run(&wt, &["checkout", "--detach", "-q"]);

    let error = checkout
        .discard_worktree(&wt, "vmux/feat", false)
        .unwrap_err();

    assert!(!error.0.is_empty());
    assert!(wt.is_dir());
}

#[test]
fn head_ref_and_checkout_root() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    assert_eq!(
        String::try_from(&CheckoutInfo::try_from(repo.path()).unwrap()).unwrap(),
        "main"
    );
    assert_eq!(
        CheckoutInfo::try_from(repo.path())
            .unwrap()
            .root
            .canonicalize()
            .unwrap(),
        repo.path().canonicalize().unwrap()
    );
}

#[test]
fn detects_linked_worktree() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    assert!(!LinkedCheckout::from(repo.path()).0, "main worktree");
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    assert!(LinkedCheckout::from(wt.as_path()).0, "linked worktree");
}

#[test]
fn resolves_repository_marked_bare_with_dot_git_directory() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    test_repo::run(repo.path(), &["config", "core.bare", "true"]);

    let info = CheckoutInfo::try_from(repo.path()).unwrap();

    assert_eq!(info.root, repo.path().canonicalize().unwrap());
    assert_eq!(
        info.common_dir,
        repo.path().join(".git").canonicalize().unwrap()
    );
}

#[test]
fn bare_repository_named_dot_git_remains_its_own_root() {
    let path = Path::new("/tmp/example/.git");
    assert_eq!(CheckoutInfo::bare_checkout_root(path, path), path);
}

#[test]
fn add_existing_recovers_only_the_same_stale_registration() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    fs::remove_dir_all(&wt).unwrap();

    let recovered = checkout
        .add_existing_worktree(&wt, "vmux/feat", "main")
        .unwrap();

    assert!(recovered.path.is_dir());
    assert_eq!(
        String::try_from(&CheckoutInfo::try_from(recovered.path.as_path()).unwrap()).unwrap(),
        "vmux/feat"
    );
}

#[test]
fn add_existing_rejects_branch_registered_elsewhere() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let first = repo.path().join(".worktrees/first");
    let second = repo.path().join(".worktrees/second");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, first.as_path(), "vmux/feat", "main")).unwrap();
    fs::create_dir_all(second.parent().unwrap()).unwrap();

    let error = checkout
        .add_existing_worktree(&second, "vmux/feat", "main")
        .unwrap_err();

    assert!(error.0.contains("registered to another worktree"));
    assert!(!second.exists());
}

#[test]
fn repo_info_reports_branch_and_dirtiness() {
    let not_repo = tempfile::tempdir().unwrap();
    assert!(RepoInfo::try_from(not_repo.path()).is_err(), "non-repo dir");
    let repo = test_repo::init();
    commit_initial(repo.path());
    let info = RepoInfo::try_from(repo.path()).expect("is a repo");
    assert_eq!(info.branch, "main");
    assert_eq!(info.base_ref, "main");
    assert!(!info.is_worktree);
    assert_eq!(info.uncommitted, 0);
    test_repo::write(repo.path(), "dirty.txt", "x\n");
    assert_eq!(RepoInfo::try_from(repo.path()).unwrap().uncommitted, 1);

    let wt = repo.path().join(".worktrees/feat");
    let repo_checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&repo_checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    let wt_info = RepoInfo::try_from(wt.as_path()).expect("worktree is a repo");
    assert!(wt_info.is_worktree);
    assert_eq!(wt_info.branch, "vmux/feat");
}

#[test]
fn repository_init_makes_the_selected_directory_a_checkout() {
    let workspace = tempfile::tempdir().unwrap();

    let checkout = CheckoutInfo::try_from(InitCheckout(workspace.path())).unwrap();

    assert_eq!(checkout.root, workspace.path().canonicalize().unwrap());
    assert!(workspace.path().join(".git").is_dir());
}

#[test]
fn initial_snapshot_commits_existing_files_once() {
    let repository = tempfile::tempdir().unwrap();
    let checkout = CheckoutInfo::try_from(InitCheckout(repository.path())).unwrap();
    fs::write(repository.path().join("note.md"), "# Note\n").unwrap();

    <()>::try_from(InitialSnapshot(&checkout, "Initialize")).unwrap();
    <()>::try_from(InitialSnapshot(&checkout, "Ignored")).unwrap();

    let (count, _, ok) = CommandText::try_from((
        repository.path(),
        ["rev-list", "--count", "HEAD"].as_slice(),
    ))
    .unwrap()
    .0;
    assert!(ok);
    assert_eq!(count.trim(), "1");
    let (tracked, _, ok) =
        CommandText::try_from((repository.path(), ["ls-files", "note.md"].as_slice()))
            .unwrap()
            .0;
    assert!(ok);
    assert_eq!(tracked.trim(), "note.md");
}

#[test]
fn branch_holders_name_the_checkout_that_has_each_branch() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    test_repo::run(repo.path(), &["branch", "spare", "main"]);

    let holders = Vec::<BranchHolder>::try_from(&checkout).unwrap();
    let held = |branch: &str| {
        holders
            .iter()
            .find(|holder| holder.branch == branch)
            .unwrap_or_else(|| panic!("{branch} listed"))
            .checkout
            .clone()
    };

    assert_eq!(
        held("vmux/feat").map(|p| p.canonicalize().unwrap()),
        Some(wt.canonicalize().unwrap()),
        "a branch checked out in a worktree names that worktree"
    );
    assert_eq!(
        held("spare"),
        None,
        "a branch nothing has checked out is free for a new worktree"
    );
}

#[test]
fn branch_holders_ignore_deleted_worktree_checkouts() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    fs::remove_dir_all(&wt).unwrap();

    let holder = Vec::<BranchHolder>::try_from(&checkout)
        .unwrap()
        .into_iter()
        .find(|holder| holder.branch == "vmux/feat")
        .unwrap();

    assert_eq!(holder.checkout, None);
}

#[test]
fn a_numstat_counts_files_and_ignores_binary_line_totals() {
    let change = BranchChange::summed("3\t1\tsrc/a.rs\n10\t0\tsrc/b.rs\n-\t-\tlogo.png\n");

    assert_eq!(change.insertions, 13);
    assert_eq!(change.deletions, 1);
    assert_eq!(change.changed_files, 3);
}

#[test]
fn a_held_branch_reports_what_it_changed_since_the_base() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    test_repo::write(&wt, "added.txt", "one\ntwo\nthree\n");
    test_repo::write(&wt, "seed.txt", "");
    test_repo::run(&wt, &["add", "added.txt", "seed.txt"]);
    test_repo::run(&wt, &["commit", "-qm", "work"]);

    let info = RepoInfo::try_from(wt.as_path()).unwrap();
    assert_eq!(
        String::from(&info),
        repo.path().file_name().unwrap().to_string_lossy()
    );
    assert_eq!(info.base_ref, "main");
    assert_eq!(info.changed_files, 0);
    assert_eq!(info.insertions, 0);
    assert_eq!(info.deletions, 0);

    assert_eq!(
        BranchChange::from((repo.path(), wt.as_path(), "vmux/feat")),
        BranchChange {
            changed_files: 2,
            insertions: 3,
            deletions: 1,
        },
        "a worktree branch is measured from where it left the base, in that direction"
    );
    assert_eq!(
        BranchChange::from((repo.path(), repo.path(), "main")),
        BranchChange::default(),
        "the base branch has nothing to report against itself"
    );
}

#[test]
fn a_worktree_counts_the_work_it_has_not_committed_yet() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    test_repo::write(&wt, "seed.txt", "seed\nscratch\n");

    assert_eq!(
        BranchChange::from((repo.path(), wt.as_path(), "vmux/feat")),
        BranchChange {
            changed_files: 1,
            insertions: 1,
            deletions: 0,
        },
        "an agent's work sits in the working tree long before it is a commit"
    );
}

#[test]
fn an_unheld_branch_is_left_unmeasured() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    test_repo::run(repo.path(), &["branch", "spare", "main"]);
    test_repo::write(repo.path(), "later.txt", "a\nb\n");
    test_repo::run(repo.path(), &["add", "later.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "later"]);
    test_repo::run(repo.path(), &["branch", "-f", "spare", "HEAD"]);

    let holders =
        Vec::<BranchHolder>::try_from(&CheckoutInfo::try_from(repo.path()).unwrap()).unwrap();
    let spare = holders
        .iter()
        .find(|holder| holder.branch == "spare")
        .expect("spare listed");

    assert_eq!(spare.checkout, None);
    assert_eq!(
        spare.change,
        BranchChange::default(),
        "unheld branches stay cheap until a worktree needs their full change summary"
    );
}

#[test]
fn local_branches_lists_main_and_worktree_branches() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    assert!(
        Vec::<String>::try_from(&CheckoutInfo::try_from(repo.path()).unwrap())
            .unwrap()
            .iter()
            .any(|b| b == "main")
    );
    let wt = repo.path().join(".worktrees/feat");
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    assert!(
        Vec::<String>::try_from(&checkout)
            .unwrap()
            .iter()
            .any(|b| b == "vmux/feat"),
        "worktree branch is listed"
    );
}

#[test]
fn info_exclude_path_shared_across_main_and_linked_worktree() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    let main_excl = checkout.exclude_path().expect("main exclude");
    assert!(main_excl.ends_with("info/exclude"), "{main_excl:?}");
    let wt = repo.path().join(".worktrees/feat");
    WorktreeInfo::try_from((&checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    let wt_excl = CheckoutInfo::try_from(wt.as_path())
        .unwrap()
        .exclude_path()
        .expect("worktree exclude");
    assert_eq!(
        wt_excl, main_excl,
        "exclude resolves to the shared common dir"
    );
}

#[test]
fn common_dir_identifies_repository_across_worktrees() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let repo_checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&repo_checkout, wt.as_path(), "vmux/feat", "main")).unwrap();

    let other = test_repo::init();
    commit_initial(other.path());
    let not_repo = tempfile::tempdir().unwrap();

    let main_common = CheckoutInfo::try_from(repo.path()).unwrap().common_dir;
    assert_eq!(
        CheckoutInfo::try_from(wt.as_path()).unwrap().common_dir,
        main_common
    );
    assert_ne!(
        CheckoutInfo::try_from(other.path()).unwrap().common_dir,
        main_common
    );
    assert!(CheckoutInfo::try_from(not_repo.path()).is_err());
}

#[cfg(unix)]
#[test]
fn worktree_mutation_lock_is_shared_across_checkouts() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let repo_checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&repo_checkout, wt.as_path(), "vmux/feat", "main")).unwrap();
    let lock = WorktreeFileLockGuard::acquire(repo.path()).unwrap();
    let competing = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(
            CheckoutInfo::try_from(wt.as_path())
                .unwrap()
                .common_dir
                .join("vmux-worktrees.lock"),
        )
        .unwrap();

    assert_ne!(
        unsafe { libc::flock(competing.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
        0
    );
    drop(lock);
    assert_eq!(
        unsafe { libc::flock(competing.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
        0
    );
}

#[test]
fn submodule_project_roots_use_the_primary_checkout_instead_of_git_modules() {
    let child = test_repo::init();
    commit_initial(child.path());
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
    let checkout = parent.path().join("client").canonicalize().unwrap();
    let info = RepoInfo::try_from(checkout.as_path()).unwrap();
    assert_eq!(<&Path>::from(&info), checkout);
    assert_eq!(String::from(&info), "client");
    let linked = parent.path().join("linked-client");
    test_repo::run(
        &checkout,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature",
            linked.to_str().unwrap(),
        ],
    );
    let info = RepoInfo::try_from(linked.as_path()).unwrap();
    assert_eq!(<&Path>::from(&info), checkout);
    assert_eq!(
        LinkedRepoRoot::try_from(linked.as_path()).unwrap().0,
        checkout
    );
}

#[test]
fn checkout_info_reports_root_and_shared_common_dir() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let wt = repo.path().join(".worktrees/feat");
    let repo_checkout = CheckoutInfo::try_from(repo.path()).unwrap();
    WorktreeInfo::try_from((&repo_checkout, wt.as_path(), "vmux/feat", "main")).unwrap();

    let main = CheckoutInfo::try_from(repo.path()).unwrap();
    let linked = CheckoutInfo::try_from(wt.as_path()).unwrap();

    assert_eq!(main.root, repo.path().canonicalize().unwrap());
    assert_eq!(linked.root, wt.canonicalize().unwrap());
    assert_eq!(linked.common_dir, main.common_dir);
}

#[test]
fn checkout_info_handles_newline_in_checkout_path() {
    let repo = tempfile::Builder::new()
        .prefix("vmux\ncheckout-")
        .tempdir()
        .unwrap();
    test_repo::run(repo.path(), &["init", "-q", "-b", "main"]);
    test_repo::run(repo.path(), &["config", "user.email", "t@example.com"]);
    test_repo::run(repo.path(), &["config", "user.name", "Test"]);
    test_repo::run(repo.path(), &["config", "commit.gpgsign", "false"]);

    let info = CheckoutInfo::try_from(repo.path()).unwrap();

    assert_eq!(info.root, repo.path().canonicalize().unwrap());
}

#[test]
fn checkout_info_rejects_root_outside_input_directory() {
    let repo = test_repo::init();
    commit_initial(repo.path());
    let outside = tempfile::tempdir().unwrap();
    let outside_path = outside.path().to_string_lossy();
    let (_, stderr, ok) = CommandText::try_from((
        repo.path(),
        ["config", "core.worktree", outside_path.as_ref()].as_slice(),
    ))
    .unwrap()
    .0;
    assert!(ok, "git config failed: {stderr}");

    assert!(CheckoutInfo::try_from(repo.path()).is_err());
}
