use std::os::fd::AsRawFd;
use std::process::Command;
use std::time::{Duration, Instant};

use vmux_ecs::{OperationBundle, OperationState, OperationTarget};

use super::super::*;
use super::fixture::CheckoutFixture;

#[test]
fn repository_mutation_lock_is_held_until_worktree_creation_finishes() {
    let mut fixture = CheckoutFixture::new();
    fixture.wait_for_creation();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(fixture.repository.path().join(".git/vmux-worktrees.lock"))
        .unwrap();
    assert_ne!(
        unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
        0
    );
    let activation = fixture.finish_creation();
    let deadline = Instant::now() + Duration::from_secs(1);
    while unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        assert!(
            Instant::now() < deadline,
            "repository mutation lock was not released after worktree creation finished"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        activation
            .execution_dir
            .starts_with(fixture.storage.path().canonicalize().unwrap())
    );
    assert!(activation.execution_dir.join(".git").is_file());
    let branch = Command::new("git")
        .current_dir(&activation.execution_dir)
        .args(["branch", "--show-current"])
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .unwrap();
    assert!(branch.status.success());
    assert_eq!(
        String::from_utf8(branch.stdout).unwrap().trim(),
        "vmux/work"
    );
}

#[test]
fn checkout_lock_retry_progresses_while_the_long_io_lane_is_busy() {
    let mut fixture = CheckoutFixture::new();
    fixture.release_creation();
    let mut tasks = Vec::new();
    let mut releases = Vec::new();
    let (entered, started) = std::sync::mpsc::channel();
    for _ in 0..2 {
        let (release, waiting) = std::sync::mpsc::channel();
        let entered = entered.clone();
        let task = fixture
            .app
            .world()
            .resource::<vmux_job::blocking::BlockingRuntime>()
            .try_spawn(vmux_job::blocking::Lane::Long, None, move || {
                entered.send(()).unwrap();
                let _ = waiting.recv_timeout(Duration::from_secs(10));
            })
            .unwrap();
        tasks.push(task);
        releases.push(release);
    }
    for _ in 0..2 {
        started.recv_timeout(Duration::from_secs(1)).unwrap();
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(fixture.repository.path().join(".git/vmux-worktrees.lock"))
        .unwrap();
    assert_eq!(
        unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
        0
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    while fixture
        .app
        .world()
        .get::<RetryDeadline>(fixture.operation)
        .is_none()
    {
        fixture.app.update();
        assert!(
            Instant::now() < deadline,
            "checkout did not wait for the repository lock"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    drop(lock);
    let activation = fixture.finish_creation();
    assert!(activation.execution_dir.join("seed.txt").is_file());
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    for release in releases {
        release.send(()).unwrap();
    }
    drop(tasks);
}

#[test]
fn completed_cancellation_retires_checkout_and_unused_repository_entities() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert!(
        !activation.execution_dir.exists(),
        "retained: {:?}",
        fixture
            .app
            .world()
            .get::<RetainedReason>(fixture.operation)
            .map(|reason| &reason.0)
    );
    fixture.app.update();
    let world = fixture.app.world_mut();
    let mut checkouts = world.query_filtered::<Entity, With<lease::Checkout>>();
    assert_eq!(checkouts.iter(world).count(), 0);
    let mut repositories = world.query_filtered::<Entity, With<lease::Repository>>();
    assert_eq!(repositories.iter(world).count(), 0);
}

#[test]
fn native_cleanup_hold_survives_target_removal_until_its_owner_releases_it() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    let owner = fixture
        .app
        .world_mut()
        .spawn(OperationBundle::try_new("native-rebind").unwrap().running())
        .id();
    fixture.app.world_mut().write_message(HoldCheckout {
        operation: fixture.operation,
        owner,
    });
    let target = fixture
        .app
        .world()
        .get::<OperationTarget>(fixture.operation)
        .unwrap()
        .entity();
    fixture.app.world_mut().despawn(target);
    for _ in 0..30 {
        fixture.app.update();
        assert!(activation.execution_dir.exists());
        assert_ne!(
            fixture.app.world().get::<OperationState>(fixture.operation),
            Some(&OperationState::Canceled)
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    fixture.app.world_mut().write_message(ReleaseCheckout {
        operation: fixture.operation,
        owner,
    });
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert!(!activation.execution_dir.exists());
}

#[test]
fn a_lost_native_hold_owner_retains_the_checkout_and_its_branch() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    let owner = fixture
        .app
        .world_mut()
        .spawn(OperationBundle::try_new("native-rebind").unwrap().running())
        .id();
    fixture.app.world_mut().write_message(HoldCheckout {
        operation: fixture.operation,
        owner,
    });
    fixture.app.update();
    fixture.app.world_mut().despawn(owner);
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert_eq!(
        std::fs::read(activation.execution_dir.join("seed.txt")).unwrap(),
        b"seed\n"
    );
    assert!(
        fixture
            .git(
                fixture.repository.path(),
                &["rev-parse", "--verify", "refs/heads/vmux/work"]
            )
            .status
            .success()
    );
}

#[test]
fn same_frame_native_hold_and_release_do_not_block_cleanup() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    let owner = fixture
        .app
        .world_mut()
        .spawn(OperationBundle::try_new("native-rebind").unwrap().running())
        .id();
    fixture.app.world_mut().write_message(HoldCheckout {
        operation: fixture.operation,
        owner,
    });
    fixture.app.world_mut().write_message(ReleaseCheckout {
        operation: fixture.operation,
        owner,
    });
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert!(!activation.execution_dir.exists());
}

#[test]
fn canceled_create_does_not_start_repository_mutation() {
    let mut fixture = CheckoutFixture::new();
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    let branches = fixture.git(
        fixture.repository.path(),
        &["branch", "--format=%(refname:short)"],
    );
    assert!(branches.status.success());
    assert_eq!(String::from_utf8(branches.stdout).unwrap().trim(), "main");
    assert_eq!(
        std::fs::read_dir(fixture.storage.path()).unwrap().count(),
        0
    );
}

#[test]
fn cancel_during_git_add_drains_before_cleaning_the_created_checkout() {
    let mut fixture = CheckoutFixture::new();
    fixture.wait_for_creation();
    let checkout = fixture.checkout_path();
    fixture.cancel();
    fixture.app.update();
    assert!(checkout.exists());
    assert_ne!(
        fixture.app.world().get::<OperationState>(fixture.operation),
        Some(&OperationState::Canceled)
    );
    fixture.release_creation();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert!(
        !checkout.exists(),
        "retained: {:?}",
        fixture
            .app
            .world()
            .get::<RetainedReason>(fixture.operation)
            .map(|reason| &reason.0)
    );
    let branch = fixture.git(
        fixture.repository.path(),
        &["rev-parse", "--verify", "refs/heads/vmux/work"],
    );
    assert!(!branch.status.success());
    assert_eq!(
        std::fs::read_dir(checkout.parent().unwrap().join(".leases"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn cancel_removes_only_a_clean_uncommitted_checkout() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert!(
        !activation.execution_dir.exists(),
        "retained: {:?}",
        fixture
            .app
            .world()
            .get::<RetainedReason>(fixture.operation)
            .map(|reason| &reason.0)
    );
    let branches = fixture.git(
        fixture.repository.path(),
        &["branch", "--format=%(refname:short)"],
    );
    assert!(branches.status.success());
    assert_eq!(String::from_utf8(branches.stdout).unwrap().trim(), "main");
}

#[test]
fn canceled_checkout_retains_tracked_untracked_and_ignored_files() {
    for name in ["seed.txt", "untracked.txt", "ignored.txt"] {
        let mut fixture = CheckoutFixture::new();
        std::fs::write(
            fixture.repository.path().join(".git/info/exclude"),
            "ignored.txt\n",
        )
        .unwrap();
        let activation = fixture.finish_creation();
        std::fs::write(activation.execution_dir.join(name), "user work\n").unwrap();
        fixture.cancel();
        assert_eq!(fixture.complete(), OperationState::Canceled);
        assert_eq!(
            std::fs::read_to_string(activation.execution_dir.join(name)).unwrap(),
            "user work\n"
        );
        let branch = fixture.git(&activation.execution_dir, &["branch", "--show-current"]);
        assert!(branch.status.success());
        assert_eq!(
            String::from_utf8(branch.stdout).unwrap().trim(),
            "vmux/work"
        );
        assert_eq!(
            std::fs::read_dir(activation.execution_dir.parent().unwrap().join(".leases"))
                .unwrap()
                .count(),
            1
        );
    }
}

#[test]
fn canceled_checkout_retains_commits_created_after_preparation() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    std::fs::write(activation.execution_dir.join("seed.txt"), "user commit\n").unwrap();
    assert!(
        fixture
            .git(&activation.execution_dir, &["add", "seed.txt"])
            .status
            .success()
    );
    let commit = fixture.git(
        &activation.execution_dir,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--no-gpg-sign",
            "--quiet",
            "--message",
            "user work",
        ],
    );
    assert!(commit.status.success());
    let before = fixture.git(&activation.execution_dir, &["rev-parse", "HEAD"]);
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    let after = fixture.git(&activation.execution_dir, &["rev-parse", "HEAD"]);
    assert!(after.status.success());
    assert_eq!(before.stdout, after.stdout);
    assert_eq!(
        std::fs::read_to_string(activation.execution_dir.join("seed.txt")).unwrap(),
        "user commit\n"
    );
}

#[test]
fn canceled_checkout_does_not_delete_a_replacement_directory() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    let retained = activation.execution_dir.with_extension("original");
    std::fs::rename(&activation.execution_dir, &retained).unwrap();
    std::fs::create_dir(&activation.execution_dir).unwrap();
    std::fs::write(activation.execution_dir.join("user.txt"), "replacement\n").unwrap();
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert!(retained.join("seed.txt").is_file());
    assert_eq!(
        std::fs::read_to_string(activation.execution_dir.join("user.txt")).unwrap(),
        "replacement\n"
    );
}

#[test]
fn removing_the_request_target_cancels_and_cleans_its_checkout() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    let target = fixture
        .app
        .world()
        .get::<OperationTarget>(fixture.operation)
        .unwrap()
        .entity();
    fixture.app.world_mut().entity_mut(target).despawn();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert!(
        !activation.execution_dir.exists(),
        "retained: {:?}",
        fixture
            .app
            .world()
            .get::<RetainedReason>(fixture.operation)
            .map(|reason| &reason.0)
    );
}

#[test]
fn failure_after_git_creates_the_checkout_drains_and_retains_unverified_ownership() {
    let mut fixture = CheckoutFixture::new();
    let hook = fixture.repository.path().join(".git/hooks/post-checkout");
    let script = std::fs::read_to_string(&hook).unwrap();
    std::fs::write(&hook, format!("{script}exit 1\n")).unwrap();
    fixture.wait_for_creation();
    let checkout = fixture.checkout_path();
    fixture.release_creation();
    assert_eq!(fixture.complete(), OperationState::Failed);
    assert!(checkout.exists());
    let branch = fixture.git(
        fixture.repository.path(),
        &["rev-parse", "--verify", "refs/heads/vmux/work"],
    );
    assert!(branch.status.success());
}

#[test]
fn failed_add_retains_an_externally_created_checkout() {
    let mut fixture = CheckoutFixture::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        if fixture
            .app
            .world()
            .get::<Progress>(fixture.operation)
            .is_some_and(|progress| progress.0 == Phase::JournalDirectory)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "checkout reservation did not complete"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let path = fixture
        .app
        .world()
        .get::<Destination>(fixture.operation)
        .unwrap()
        .0
        .clone();
    let branch = fixture
        .app
        .world()
        .get::<RequestedBranch>(fixture.operation)
        .unwrap()
        .0
        .clone();
    let revision = fixture
        .app
        .world()
        .get::<CreationRevision>(fixture.operation)
        .unwrap()
        .0
        .clone();
    fixture.release_creation();
    let external = fixture.git(
        fixture.repository.path(),
        &[
            "worktree",
            "add",
            "-b",
            &branch,
            path.to_str().unwrap(),
            &revision,
        ],
    );
    assert!(
        external.status.success(),
        "{}",
        String::from_utf8_lossy(&external.stderr)
    );
    assert_eq!(fixture.complete(), OperationState::Failed);
    assert!(path.join(".git").is_file());
    let reference = format!("refs/heads/{branch}");
    assert!(
        fixture
            .git(
                fixture.repository.path(),
                &["rev-parse", "--verify", &reference]
            )
            .status
            .success()
    );
}
