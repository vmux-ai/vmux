use bevy_ecs::prelude::*;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use vmux_git::worktree;

use vmux_contract::{PageOpenDeferred, PageOpenError};
use vmux_git::worktree::CheckoutInfo;

use super::super::reconcile::TabWorktreeTask;
use super::super::*;
use super::fixture::{CheckoutFixture, git, init_repo};
use crate::tab::{Tab, TabWorkspace, TabWorktree, TabWorktreeUnavailable};

#[test]
fn sanitize_slug_normalizes() {
    assert_eq!(WorktreeName::sanitized("Auth Refactor!").0, "auth-refactor");
    assert_eq!(WorktreeName::sanitized("  a//b  ").0, "a-b");
    assert_eq!(WorktreeName::sanitized("***").0, "task");
    assert_eq!(WorktreeName::sanitized("").0, "task");
}

#[test]
fn create_worktree_blocking_uses_repository_hashed_global_root() {
    let repo = init_repo();
    let managed_root = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
    let activation = CheckoutFixture::new(repo.path(), managed_root.path())
        .create("Auth Refactor")
        .unwrap();
    let checkout_dir = PathBuf::from(&activation.metadata.checkout_dir);
    let managed_root = managed_root.path().canonicalize().unwrap();
    assert_eq!(activation.metadata.branch, "vmux/auth-refactor");
    assert!(checkout_dir.is_dir());
    assert!(
        checkout_dir.starts_with(&managed_root)
            && checkout_dir.ends_with("auth-refactor")
            && checkout_dir
                .parent()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.rsplit_once('-')
                        .is_some_and(|(_, hash)| hash.len() == 12)
                }),
        "path is <managed-root>/<repo-hash>/auth-refactor: {checkout_dir:?}"
    );
    assert_eq!(activation.execution_dir, checkout_dir);
}

#[test]
fn create_worktree_for_branch_uses_exact_valid_branch() {
    let repo = init_repo();
    let managed_root = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();

    let activation = CheckoutFixture::new(repo.path(), managed_root.path())
        .branch("vmux/fix-dashboard-tests")
        .unwrap();

    assert_eq!(activation.metadata.branch, "vmux/fix-dashboard-tests");
    assert!(activation.execution_dir.ends_with("fix-dashboard-tests"));
    assert_eq!(
        CheckoutInfo::try_from(activation.execution_dir.as_path())
            .unwrap()
            .head_ref()
            .unwrap(),
        "vmux/fix-dashboard-tests"
    );
}

#[test]
fn create_worktree_for_branch_initializes_unborn_repository() {
    let repo = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
    git(repo.path(), &["init", "-q", "-b", "main"]);
    git(repo.path(), &["config", "user.email", "t@example.com"]);
    git(repo.path(), &["config", "user.name", "Test"]);
    git(repo.path(), &["config", "commit.gpgsign", "false"]);
    let managed_root = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();

    let activation = CheckoutFixture::new(repo.path(), managed_root.path())
        .branch("feat/izakaya-website")
        .unwrap();

    assert_eq!(activation.metadata.base_ref, "main");
    assert_eq!(
        CheckoutInfo::try_from(activation.execution_dir.as_path())
            .unwrap()
            .head_ref()
            .unwrap(),
        "feat/izakaya-website"
    );
    assert_eq!(
        CheckoutInfo::try_from(repo.path())
            .unwrap()
            .head_ref()
            .unwrap(),
        "main"
    );
}

#[test]
fn create_worktree_from_repository_marked_bare() {
    let repo = init_repo();
    git(repo.path(), &["config", "core.bare", "true"]);
    let managed_root = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();

    let activation = CheckoutFixture::new(repo.path(), managed_root.path())
        .branch("vmux/bare-source")
        .unwrap();

    assert_eq!(activation.metadata.branch, "vmux/bare-source");
    assert_eq!(
        CheckoutInfo::try_from(activation.execution_dir.as_path())
            .unwrap()
            .head_ref()
            .unwrap(),
        "vmux/bare-source"
    );
}

#[test]
fn create_worktree_for_branch_rejects_existing_or_invalid_branch() {
    let repo = init_repo();
    let managed_root = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
    git(repo.path(), &["branch", "vmux/existing"]);

    let existing = CheckoutFixture::new(repo.path(), managed_root.path())
        .branch("vmux/existing")
        .unwrap_err();
    let invalid = CheckoutFixture::new(repo.path(), managed_root.path())
        .branch("bad branch")
        .unwrap_err();

    assert!(existing.contains("already exists"));
    assert!(!invalid.is_empty());
}

#[test]
fn generated_tab_names_use_project_name_as_slug_hint() {
    assert_eq!(
        WorktreeName::hint("Tab 2", Path::new("/repo/dashboard")).0,
        "dashboard"
    );
    assert_eq!(
        WorktreeName::hint("Auth Refactor", Path::new("/repo/dashboard")).0,
        "Auth Refactor"
    );
}

#[test]
fn create_worktree_preserves_nested_project_directory() {
    let repo = init_repo();
    let nested = repo.path().join("crates/app");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("main.rs"), "fn main() {}\n").unwrap();
    git(repo.path(), &["add", "crates/app/main.rs"]);
    git(repo.path(), &["commit", "-qm", "nested project"]);
    let managed_root = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();

    let activation = CheckoutFixture::new(&nested, managed_root.path())
        .create("nested")
        .unwrap();

    assert!(activation.execution_dir.ends_with("nested/crates/app"));
    assert!(activation.execution_dir.join("main.rs").is_file());
}

#[test]
fn checkout_allocation_skips_existing_branch_name() {
    let repo = init_repo();
    let managed = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
    git(repo.path(), &["branch", "vmux/feat"]);
    let activation = CheckoutFixture::new(repo.path(), managed.path())
        .create("feat")
        .unwrap();
    assert_eq!(
        CheckoutInfo::try_from(activation.execution_dir.as_path())
            .unwrap()
            .head_ref()
            .unwrap(),
        "vmux/feat-2"
    );
}

#[test]
fn an_interrupted_restore_with_a_ready_checkout_releases_deferred_page_open() {
    for superseded in [false, true] {
        let repo = init_repo();
        let managed = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
        let activation = CheckoutFixture::new(repo.path(), managed.path())
            .create("ready")
            .unwrap();
        let mut app = App::new();
        app.world_mut().spawn((
            Name::new("Managed worktree root"),
            ManagedWorktreeRoot(managed.path().to_path_buf()),
        ));
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            worktree::JobsPlugin,
            WorktreePlugin,
        ));
        let tab = app
            .world_mut()
            .spawn((
                Tab {
                    name: "ready".into(),
                    startup_dir: Some(activation.execution_dir.to_string_lossy().into_owned()),
                },
                TabWorkspace {
                    project_dir: repo.path().to_string_lossy().into_owned(),
                },
                activation.metadata.clone(),
            ))
            .id();
        app.update();
        let task = app.world().get::<TabWorktreeTask>(tab).unwrap();
        let operation = task.operation;
        let revision = task.revision;
        app.world_mut()
            .entity_mut(tab)
            .insert(activation.ready.clone());
        if superseded {
            app.world_mut()
                .entity_mut(tab)
                .insert(CheckoutTargetRevision(revision + 1));
        } else {
            app.world_mut().write_message(CancelCheckout { operation });
        }
        let waiting = app
            .world_mut()
            .spawn((PageOpenWaitForWorktree { tab }, PageOpenDeferred))
            .id();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            app.update();
            if app
                .world()
                .get::<PageOpenWaitForWorktree>(waiting)
                .is_none()
                && app.world().get::<vmux_ecs::OperationState>(operation)
                    == Some(&vmux_ecs::OperationState::Canceled)
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "ready checkout kept page open deferred after restore interruption"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(app.world().get::<PageOpenDeferred>(waiting).is_none());
        assert!(app.world().get::<PageOpenError>(waiting).is_none());
        assert_eq!(
            std::fs::read(activation.execution_dir.join("seed.txt")).unwrap(),
            b"seed\n"
        );
    }
}

#[test]
fn reconcile_recovers_missing_worktree_without_dropping_metadata() {
    let repo = init_repo();
    let managed_root = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
    let activation = CheckoutFixture::new(repo.path(), managed_root.path())
        .create("recover")
        .unwrap();
    let checkout_dir = PathBuf::from(&activation.metadata.checkout_dir);
    std::fs::remove_dir_all(&checkout_dir).unwrap();
    let mut app = App::new();
    app.world_mut().spawn((
        Name::new("Managed worktree root"),
        ManagedWorktreeRoot(managed_root.path().to_path_buf()),
    ));
    app.add_plugins((
        vmux_ecs::time::TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                name: "recover".into(),
                startup_dir: Some(activation.execution_dir.to_string_lossy().into_owned()),
            },
            TabWorkspace {
                project_dir: repo.path().to_string_lossy().into_owned(),
            },
            activation.metadata,
        ))
        .id();

    for _ in 0..1000 {
        app.update();
        if app.world().get::<TabWorktreeReady>(tab).is_some()
            || app.world().get::<TabWorktreeUnavailable>(tab).is_some()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    assert!(
        checkout_dir.is_dir(),
        "{:?}",
        app.world().get::<TabWorktreeUnavailable>(tab)
    );
    assert!(app.world().get::<TabWorktree>(tab).is_some());
    assert!(app.world().get::<TabWorktreeUnavailable>(tab).is_none());
}

#[test]
fn recovery_recreates_pruned_managed_registration() {
    let repo = init_repo();
    let managed_root = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
    let activation = CheckoutFixture::new(repo.path(), managed_root.path())
        .create("recover")
        .unwrap();
    std::fs::remove_dir_all(&activation.metadata.checkout_dir).unwrap();
    git(repo.path(), &["worktree", "prune", "--expire", "now"]);
    let tab = Tab {
        name: "recover".into(),
        startup_dir: Some(activation.execution_dir.to_string_lossy().into_owned()),
    };
    let workspace = TabWorkspace {
        project_dir: repo.path().to_string_lossy().into_owned(),
    };

    let recovered = CheckoutFixture::new(Path::new(&workspace.project_dir), managed_root.path())
        .restore(&tab, &activation.metadata)
        .unwrap();

    assert!(recovered.execution_dir.is_dir());
    assert_eq!(
        CheckoutInfo::try_from(recovered.execution_dir.as_path())
            .unwrap()
            .head_ref()
            .unwrap(),
        activation.metadata.branch
    );
}

#[test]
fn reconcile_keeps_metadata_when_recovery_fails() {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::time::TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                name: "missing".into(),
                startup_dir: Some("/no/such/vmux-worktree".into()),
            },
            TabWorkspace {
                project_dir: "/no/such/vmux-project".into(),
            },
            TabWorktree {
                repo_root: "/no/such/vmux-project".into(),
                checkout_dir: "/no/such/vmux-worktree".into(),
                branch: "vmux/missing".into(),
                base_ref: "main".into(),
            },
        ))
        .id();

    for _ in 0..200 {
        app.update();
        if app.world().get::<TabWorktreeUnavailable>(tab).is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    assert!(app.world().get::<TabWorktree>(tab).is_some());
    assert!(app.world().get::<TabWorktreeUnavailable>(tab).is_some());
}

#[test]
fn recovery_rejects_unregistered_path_outside_managed_root() {
    let repo = init_repo();
    let managed_root = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
    let activation = CheckoutFixture::new(repo.path(), managed_root.path())
        .create("managed")
        .unwrap();
    let outside_parent = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
    let outside = outside_parent.path().join("escape");
    let mut metadata = activation.metadata;
    metadata.checkout_dir = outside.to_string_lossy().into_owned();
    let tab = Tab {
        name: "managed".into(),
        startup_dir: Some(outside.to_string_lossy().into_owned()),
    };
    let workspace = TabWorkspace {
        project_dir: repo.path().to_string_lossy().into_owned(),
    };

    let error = CheckoutFixture::new(Path::new(&workspace.project_dir), managed_root.path())
        .restore(&tab, &metadata)
        .unwrap_err();

    assert!(!error.is_empty());
    assert!(!outside.exists());
}

#[cfg(unix)]
#[test]
fn managed_project_directory_cannot_escape_through_symlink() {
    let repo = init_repo();
    let nested = repo.path().join("crates/app");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("main.rs"), "fn main() {}\n").unwrap();
    git(repo.path(), &["add", "crates/app/main.rs"]);
    git(repo.path(), &["commit", "-qm", "nested project"]);
    let managed_root = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
    let activation = CheckoutFixture::new(&nested, managed_root.path())
        .create("managed")
        .unwrap();
    std::fs::remove_dir_all(&activation.execution_dir).unwrap();
    let outside = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
    symlink(outside.path(), &activation.execution_dir).unwrap();
    let tab = Tab {
        name: "managed".into(),
        startup_dir: Some(activation.execution_dir.to_string_lossy().into_owned()),
    };
    let workspace = TabWorkspace {
        project_dir: nested.to_string_lossy().into_owned(),
    };

    let error = CheckoutFixture::new(Path::new(&workspace.project_dir), managed_root.path())
        .restore(&tab, &activation.metadata)
        .unwrap_err();

    assert!(error.contains("escapes worktree"));
}

#[test]
fn restore_reconciles_at_most_one_worktree_per_frame() {
    let repo = init_repo();
    let managed_root = vmux_test::TestTempDir::new("vmux-layout-reconcile").unwrap();
    let first = CheckoutFixture::new(repo.path(), managed_root.path())
        .create("first")
        .unwrap();
    let second = CheckoutFixture::new(repo.path(), managed_root.path())
        .create("second")
        .unwrap();
    std::fs::remove_dir_all(&first.metadata.checkout_dir).unwrap();
    std::fs::remove_dir_all(&second.metadata.checkout_dir).unwrap();
    let mut app = App::new();
    app.world_mut().spawn((
        Name::new("Managed worktree root"),
        ManagedWorktreeRoot(managed_root.path().to_path_buf()),
    ));
    app.add_plugins((
        vmux_ecs::time::TimePlugin,
        vmux_ecs::OperationPlugin,
        worktree::JobsPlugin,
        WorktreePlugin,
    ));
    for activation in [first, second] {
        app.world_mut().spawn((
            Tab {
                name: "restore".into(),
                startup_dir: Some(activation.execution_dir.to_string_lossy().into_owned()),
            },
            TabWorkspace {
                project_dir: repo.path().to_string_lossy().into_owned(),
            },
            activation.metadata,
        ));
    }

    for _ in 0..1000 {
        app.update();
        let ready = app
            .world()
            .iter_entities()
            .filter(|entity| entity.contains::<TabWorktreeReady>())
            .count();
        if ready == 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        app.world()
            .iter_entities()
            .filter(|entity| entity.contains::<TabWorktreeReady>())
            .count(),
        1
    );

    for _ in 0..1000 {
        app.update();
        let ready = app
            .world()
            .iter_entities()
            .filter(|entity| entity.contains::<TabWorktreeReady>())
            .count();
        if ready == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        app.world()
            .iter_entities()
            .filter(|entity| entity.contains::<TabWorktreeReady>())
            .count(),
        2
    );
}
