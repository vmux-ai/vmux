use std::io::{Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use vmux_ecs::{Cwd, Operation, OperationState, OperationTarget};

use super::super::*;
use super::fixture::CheckoutFixture;

#[test]
fn a_directory_handle_writer_preserves_ignored_bytes_after_the_clean_check() {
    let mut fixture = CheckoutFixture::new();
    std::fs::write(
        fixture.repository.path().join(".gitignore"),
        "*.generated\n",
    )
    .unwrap();
    assert!(
        fixture
            .git(fixture.repository.path(), &["add", ".gitignore"])
            .status
            .success()
    );
    assert!(
        fixture
            .git(
                fixture.repository.path(),
                &[
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.com",
                    "commit",
                    "--no-gpg-sign",
                    "-m",
                    "ignore generated files"
                ]
            )
            .status
            .success()
    );
    let activation = fixture.finish_creation();
    let directory = std::fs::File::open(&activation.execution_dir).unwrap();
    fixture.cancel();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        if fixture
            .app
            .world()
            .get::<Progress>(fixture.operation)
            .is_some_and(|progress| progress.0 == Phase::CleanupReferences)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "cleanup did not finish its clean check"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let descriptor = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            c"late.generated".as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
            0o600,
        )
    };
    assert!(descriptor >= 0, "{}", std::io::Error::last_os_error());
    let mut file = unsafe { std::fs::File::from_raw_fd(descriptor) };
    file.write_all(b"late ignored bytes\n").unwrap();
    file.sync_all().unwrap();
    drop(file);
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert_eq!(
        std::fs::read(activation.execution_dir.join("late.generated")).unwrap(),
        b"late ignored bytes\n"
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
    drop(directory);
}

#[test]
fn a_file_handle_writer_is_preserved_and_returned_from_custody() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(activation.execution_dir.join("seed.txt"))
        .unwrap();
    fixture.cancel();
    let path = fixture.wait_for_custody();
    assert!(
        !activation.execution_dir.exists(),
        "retained: {:?}",
        fixture
            .app
            .world()
            .get::<RetainedReason>(fixture.operation)
            .map(|reason| &reason.0)
    );
    assert!(path.join("seed.txt").is_file());
    file.seek(SeekFrom::Start(0)).unwrap();
    file.set_len(0).unwrap();
    file.write_all(b"writer bytes after custody\n").unwrap();
    file.sync_all().unwrap();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert_eq!(
        std::fs::read(activation.execution_dir.join("seed.txt")).unwrap(),
        b"writer bytes after custody\n"
    );
    assert!(!path.exists());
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
fn custody_return_never_overwrites_a_replacement_at_the_original_path() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    let directory = std::fs::File::open(&activation.execution_dir).unwrap();
    fixture.cancel();
    let path = fixture.wait_for_custody();
    std::fs::create_dir(&activation.execution_dir).unwrap();
    std::fs::write(
        activation.execution_dir.join("replacement.txt"),
        "replacement bytes\n",
    )
    .unwrap();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert_eq!(
        std::fs::read(activation.execution_dir.join("replacement.txt")).unwrap(),
        b"replacement bytes\n"
    );
    assert_eq!(std::fs::read(path.join("seed.txt")).unwrap(), b"seed\n");
    assert!(
        fixture
            .git(
                fixture.repository.path(),
                &["rev-parse", "--verify", "refs/heads/vmux/work"]
            )
            .status
            .success()
    );
    drop(directory);
}

#[test]
fn recovery_finds_custody_after_a_move_without_an_acknowledgement() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    fixture.cancel();
    let path = fixture.wait_for_custody();
    std::fs::write(path.join("recovered.txt"), "custody bytes\n").unwrap();
    fixture.restart_and_recover();
    assert!(
        !activation.execution_dir.exists(),
        "retained: {:?}",
        fixture
            .app
            .world()
            .get::<RetainedReason>(fixture.operation)
            .map(|reason| &reason.0)
    );
    assert_eq!(
        std::fs::read(path.join("recovered.txt")).unwrap(),
        b"custody bytes\n"
    );
    let world = fixture.app.world_mut();
    let mut recovered = world.query_filtered::<&Cwd, With<lease::Checkout>>();
    assert_eq!(
        recovered
            .iter(world)
            .map(|cwd| cwd.0.clone())
            .collect::<Vec<_>>(),
        vec![path]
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
fn nested_custody_return_preserves_foreign_files_and_recovers_the_actual_checkout() {
    for crash_before_record in [false, true] {
        let mut fixture = CheckoutFixture::new();
        let activation = fixture.finish_creation();
        let identity = std::fs::metadata(&activation.execution_dir).unwrap();
        let directory = std::fs::File::open(&activation.execution_dir).unwrap();
        fixture.cancel();
        let custody = fixture.wait_for_custody();
        fixture.wait_for_phase(Phase::CleanupCustodyReturnPlan);
        std::fs::create_dir(&activation.execution_dir).unwrap();
        std::fs::write(
            activation.execution_dir.join("foreign.txt"),
            b"foreign bytes\n",
        )
        .unwrap();
        let foreign = std::fs::metadata(&activation.execution_dir).unwrap();
        let actual = activation.execution_dir.join(custody.file_name().unwrap());
        if crash_before_record {
            fixture.wait_for_phase(Phase::CleanupCustodyInspect);
        } else {
            assert_eq!(fixture.complete(), OperationState::Canceled);
            let checkout = fixture
                .app
                .world()
                .get::<LeaseCheckout>(fixture.operation)
                .unwrap();
            assert_eq!(
                fixture.app.world().get::<Cwd>(checkout.0).unwrap().0,
                actual
            );
            let journal = fixture
                .app
                .world()
                .get::<JournalPath>(fixture.operation)
                .unwrap();
            let bytes = std::fs::read(&journal.0).unwrap();
            let record: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(record["path"], actual.to_string_lossy().as_ref());
        }
        assert_eq!(
            std::fs::read(activation.execution_dir.join("foreign.txt")).unwrap(),
            b"foreign bytes\n"
        );
        let preserved = std::fs::metadata(&activation.execution_dir).unwrap();
        assert_eq!(
            (preserved.dev(), preserved.ino()),
            (foreign.dev(), foreign.ino())
        );
        let moved = std::fs::metadata(&actual).unwrap();
        assert_eq!((moved.dev(), moved.ino()), (identity.dev(), identity.ino()));
        std::fs::write(actual.join("retained.txt"), b"retained checkout bytes\n").unwrap();
        assert_eq!(fixture.checkout_path(), actual);
        fixture.restart_and_recover();
        assert_eq!(std::fs::read(actual.join("seed.txt")).unwrap(), b"seed\n");
        assert_eq!(
            std::fs::read(actual.join("retained.txt")).unwrap(),
            b"retained checkout bytes\n"
        );
        let world = fixture.app.world_mut();
        let mut recovered = world.query_filtered::<&Cwd, With<lease::Checkout>>();
        assert_eq!(
            recovered
                .iter(world)
                .map(|cwd| cwd.0.clone())
                .collect::<Vec<_>>(),
            vec![actual]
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
        drop(directory);
    }
}

#[test]
fn nested_forward_custody_is_recoverable_before_its_observed_journal_is_written() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    let identity = std::fs::metadata(&activation.execution_dir).unwrap();
    let directory = std::fs::File::open(&activation.execution_dir).unwrap();
    fixture.cancel();
    fixture.wait_for_phase(Phase::CleanupCustodyJournal);
    let target = fixture
        .app
        .world()
        .get::<custody::Custody>(fixture.operation)
        .unwrap()
        .path
        .clone();
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("foreign.txt"), b"foreign custody parent\n").unwrap();
    let foreign = std::fs::metadata(&target).unwrap();
    fixture.wait_for_phase(Phase::CleanupCustodyRecord);
    let actual = target.join(activation.execution_dir.file_name().unwrap());
    let moved = std::fs::metadata(&actual).unwrap();
    assert_eq!((moved.dev(), moved.ino()), (identity.dev(), identity.ino()));
    assert_eq!(fixture.checkout_path(), actual);
    std::fs::write(actual.join("retained.txt"), b"nested custody bytes\n").unwrap();
    fixture.restart_and_recover();
    let preserved = std::fs::metadata(&target).unwrap();
    assert_eq!(
        (preserved.dev(), preserved.ino()),
        (foreign.dev(), foreign.ino())
    );
    assert_eq!(
        std::fs::read(target.join("foreign.txt")).unwrap(),
        b"foreign custody parent\n"
    );
    assert_eq!(
        std::fs::read(actual.join("retained.txt")).unwrap(),
        b"nested custody bytes\n"
    );
    let world = fixture.app.world_mut();
    let mut recovered = world.query_filtered::<&Cwd, With<lease::Checkout>>();
    assert_eq!(
        recovered
            .iter(world)
            .map(|cwd| cwd.0.clone())
            .collect::<Vec<_>>(),
        vec![actual]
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
    drop(directory);
}

#[test]
fn released_native_references_allow_cleanup_only_after_local_files_are_rechecked() {
    for dirty in [false, true] {
        let mut fixture = CheckoutFixture::new();
        std::fs::write(
            fixture.repository.path().join(".git/info/exclude"),
            "late.ignored\n",
        )
        .unwrap();
        let activation = fixture.finish_creation();
        let directory = std::fs::File::open(&activation.execution_dir).unwrap();
        fixture.cancel();
        fixture.wait_for_phase(Phase::CleanupReferencePause);
        let custody = fixture
            .app
            .world()
            .get::<custody::Custody>(fixture.operation)
            .unwrap()
            .path
            .clone();
        if dirty {
            std::fs::write(custody.join("late.ignored"), b"late ignored bytes\n").unwrap();
        }
        drop(directory);
        assert_eq!(fixture.complete(), OperationState::Canceled);
        if dirty {
            assert_eq!(
                std::fs::read(activation.execution_dir.join("late.ignored")).unwrap(),
                b"late ignored bytes\n"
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
        } else {
            assert!(!activation.execution_dir.exists());
            assert!(!custody.exists());
            assert!(
                !fixture
                    .git(
                        fixture.repository.path(),
                        &["rev-parse", "--verify", "refs/heads/vmux/work"]
                    )
                    .status
                    .success()
            );
        }
    }
}

#[test]
fn native_cleanup_holds_delay_adoption_and_protect_canceled_waiters() {
    for cancel_waiter in [false, true] {
        let mut fixture = CheckoutFixture::new();
        let original = fixture.operation;
        let activation = fixture.finish_creation();
        let owner = fixture
            .app
            .world_mut()
            .spawn(Operation::bundle("native-rebind").unwrap().running())
            .id();
        fixture.app.world_mut().write_message(HoldCheckout {
            operation: original,
            owner,
        });
        fixture.app.update();
        let adopter = fixture.select("vmux/work");
        fixture.wait_for_phase(Phase::Waiting);
        for _ in 0..10 {
            fixture.app.update();
            assert!(
                fixture
                    .app
                    .world()
                    .get::<PreparedCheckout>(adopter)
                    .is_none()
            );
            assert_eq!(
                std::fs::read(activation.execution_dir.join("seed.txt")).unwrap(),
                b"seed\n"
            );
        }
        if cancel_waiter {
            fixture.cancel();
            assert_eq!(fixture.complete(), OperationState::Canceled);
            assert!(activation.execution_dir.join("seed.txt").is_file());
        }
        fixture.app.world_mut().write_message(ReleaseCheckout {
            operation: original,
            owner,
        });
        if !cancel_waiter {
            let selected = fixture.finish_creation();
            assert_eq!(selected.execution_dir, activation.execution_dir);
        }
        fixture.operation = original;
        fixture.cancel();
        assert_eq!(fixture.complete(), OperationState::Canceled);
        assert_eq!(activation.execution_dir.exists(), !cancel_waiter);
        if !cancel_waiter {
            fixture.operation = adopter;
            fixture.cancel();
            assert_eq!(fixture.complete(), OperationState::Canceled);
            assert!(!activation.execution_dir.exists());
        }
    }
}

#[test]
fn adopting_a_checkout_transfers_cleanup_responsibility_to_the_latest_owner() {
    let mut fixture = CheckoutFixture::new();
    let original = fixture.operation;
    let activation = fixture.finish_creation();
    let adopted = fixture.select("vmux/work");
    let selected = fixture.finish_creation();
    assert_eq!(selected.execution_dir, activation.execution_dir);
    fixture.operation = original;
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert!(activation.execution_dir.join("seed.txt").is_file());
    fixture.operation = adopted;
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
    let branch = fixture.git(
        fixture.repository.path(),
        &["rev-parse", "--verify", "refs/heads/vmux/work"],
    );
    assert!(branch.status.success());
}

#[test]
fn a_canceled_selection_preserves_an_already_committed_checkout() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    let target = fixture
        .app
        .world()
        .get::<OperationTarget>(fixture.operation)
        .unwrap()
        .entity();
    fixture
        .app
        .world_mut()
        .entity_mut(target)
        .insert((CheckoutTargetRevision(1), activation.metadata.clone()));
    fixture.app.world_mut().write_message(CommitCheckout {
        operation: fixture.operation,
        target,
        revision: 1,
    });
    assert_eq!(fixture.complete(), OperationState::Succeeded);
    fixture.select("vmux/work");
    let selected = fixture.finish_creation();
    assert_eq!(selected.execution_dir, activation.execution_dir);
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    let branch = fixture.git(&activation.execution_dir, &["branch", "--show-current"]);
    assert!(branch.status.success());
    assert_eq!(
        String::from_utf8(branch.stdout).unwrap().trim(),
        "vmux/work"
    );
}
