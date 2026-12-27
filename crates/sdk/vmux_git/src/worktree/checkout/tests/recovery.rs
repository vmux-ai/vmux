use std::time::{Duration, Instant};

use vmux_ecs::{Cwd, OperationBundle, OperationState, OperationTarget, OperationTargetRevision};

use super::super::*;
use super::fixture::CheckoutFixture;
use crate::worktree::TabWorktree;

#[test]
fn competing_checkout_requests_do_not_exhaust_the_native_worker_pool() {
    let mut fixture = CheckoutFixture::new();
    fixture.release_creation();
    let mut operations = vec![fixture.operation];
    for _ in 0..5 {
        let target = fixture.app.world_mut().spawn_empty().id();
        let operation = fixture
            .app
            .world_mut()
            .spawn((
                Name::new("Competing checkout request"),
                vmux_ecs::Active,
                OperationBundle::try_new("checkout-contention-test").unwrap(),
                OperationTarget::new(target),
                OperationTargetRevision(1),
            ))
            .id();
        fixture.app.world_mut().write_message(CreateCheckout {
            operation,
            directory: fixture.repository.path().to_path_buf(),
            managed_root: fixture.storage.path().to_path_buf(),
            slug_hint: "work".into(),
        });
        operations.push(operation);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        fixture.app.update();
        if operations.iter().all(|operation| {
            fixture
                .app
                .world()
                .get::<PreparedCheckout>(*operation)
                .is_some()
        }) {
            break;
        }
        for operation in &operations {
            if let Some(error) = fixture.app.world().get::<Failure>(*operation) {
                panic!("competing checkout failed: {}", error.0);
            }
        }
        assert!(
            Instant::now() < deadline,
            "competing checkouts did not finish"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let branches = fixture.git(
        fixture.repository.path(),
        &["branch", "--format=%(refname:short)"],
    );
    assert!(branches.status.success());
    let mut actual: Vec<_> = String::from_utf8(branches.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    actual.sort();
    assert_eq!(
        actual,
        [
            "main",
            "vmux/work",
            "vmux/work-2",
            "vmux/work-3",
            "vmux/work-4",
            "vmux/work-5",
            "vmux/work-6"
        ]
    );
    for operation in operations {
        fixture.operation = operation;
        fixture.cancel();
        assert_eq!(fixture.complete(), OperationState::Canceled);
    }
    let remaining = fixture.git(
        fixture.repository.path(),
        &["branch", "--format=%(refname:short)"],
    );
    assert!(remaining.status.success());
    assert_eq!(String::from_utf8(remaining.stdout).unwrap().trim(), "main");
}

#[test]
fn a_finished_operation_cannot_be_restarted_by_a_duplicate_request() {
    let mut fixture = CheckoutFixture::new();
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    fixture.app.world_mut().write_message(CreateCheckout {
        operation: fixture.operation,
        directory: fixture.repository.path().into(),
        managed_root: fixture.storage.path().into(),
        slug_hint: "work".into(),
    });
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<OperationState>(fixture.operation),
        Some(&OperationState::Canceled)
    );
}

#[test]
fn target_removed_before_acceptance_does_not_create_a_checkout() {
    let mut fixture = CheckoutFixture::new();
    let target = fixture
        .app
        .world()
        .get::<OperationTarget>(fixture.operation)
        .unwrap()
        .entity();
    fixture.app.world_mut().entity_mut(target).despawn();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert_eq!(
        std::fs::read_dir(fixture.storage.path()).unwrap().count(),
        0
    );
}

#[test]
fn branch_selection_uses_configured_and_default_base_refs() {
    for configured in [None, Some("refs/heads/stable"), Some("refs/heads/missing")] {
        let mut fixture = CheckoutFixture::new();
        fixture.cancel();
        assert_eq!(fixture.complete(), OperationState::Canceled);
        fixture.release_creation();
        assert!(
            fixture
                .git(fixture.repository.path(), &["switch", "-c", "source"])
                .status
                .success()
        );
        assert!(
            fixture
                .git(fixture.repository.path(), &["branch", "stable"])
                .status
                .success()
        );
        assert!(
            fixture
                .git(fixture.repository.path(), &["branch", "feature"])
                .status
                .success()
        );
        if let Some(reference) = configured {
            assert!(
                fixture
                    .git(
                        fixture.repository.path(),
                        &["config", "branch.source.vmux-base", reference]
                    )
                    .status
                    .success()
            );
        }
        fixture.select("feature");
        let activation = fixture.finish_creation();
        let expected = if configured == Some("refs/heads/stable") {
            "stable"
        } else {
            "main"
        };
        assert_eq!(activation.metadata.base_ref, expected);
        let stored = fixture.git(
            fixture.repository.path(),
            &["config", "--get", "branch.feature.vmux-base"],
        );
        assert!(stored.status.success());
        assert_eq!(String::from_utf8(stored.stdout).unwrap().trim(), expected);
        fixture.cancel();
        assert_eq!(fixture.complete(), OperationState::Canceled);
    }
}

#[test]
fn configured_remote_base_remains_resolvable_after_checkout_selection() {
    let mut fixture = CheckoutFixture::new();
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    fixture.release_creation();
    for arguments in [
        vec!["switch", "-c", "source"],
        vec!["update-ref", "refs/remotes/origin/stable", "HEAD"],
        vec![
            "config",
            "branch.source.vmux-base",
            "refs/remotes/origin/stable",
        ],
        vec!["branch", "feature"],
    ] {
        assert!(
            fixture
                .git(fixture.repository.path(), &arguments)
                .status
                .success()
        );
    }
    fixture.select("feature");
    let activation = fixture.finish_creation();
    assert!(
        !fixture
            .git(
                fixture.repository.path(),
                &["rev-parse", "--verify", "refs/heads/stable"]
            )
            .status
            .success()
    );
    let stored = fixture.git(
        fixture.repository.path(),
        &["config", "--get", "branch.feature.vmux-base"],
    );
    assert!(stored.status.success());
    let stored = String::from_utf8(stored.stdout).unwrap();
    let resolved = fixture.git(
        fixture.repository.path(),
        &["rev-parse", "--verify", stored.trim()],
    );
    let expected = fixture.git(
        fixture.repository.path(),
        &["rev-parse", "--verify", "refs/remotes/origin/stable"],
    );
    assert!(resolved.status.success());
    assert_eq!(resolved.stdout, expected.stdout);
    assert_eq!(activation.metadata.base_ref, stored.trim());
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
}

#[test]
fn creation_from_a_detached_source_uses_the_actual_source_commit() {
    let mut fixture = CheckoutFixture::new();
    fixture.release_creation();
    assert!(
        fixture
            .git(
                fixture.repository.path(),
                &["checkout", "--detach", "--quiet", "HEAD"]
            )
            .status
            .success()
    );
    let source = fixture.git(fixture.repository.path(), &["rev-parse", "HEAD"]);
    let activation = fixture.finish_creation();
    let created = fixture.git(&activation.execution_dir, &["rev-parse", "HEAD"]);
    assert!(source.status.success());
    assert!(created.status.success());
    assert_eq!(source.stdout, created.stdout);
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
}

#[test]
fn selecting_a_missing_registered_checkout_prunes_and_recreates_it() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    fixture.commit(&activation);
    std::fs::remove_dir_all(&activation.execution_dir).unwrap();
    fixture.select("vmux/work");
    let recreated = fixture.finish_creation();
    assert_eq!(recreated.execution_dir, activation.execution_dir);
    assert_eq!(
        std::fs::read_to_string(recreated.execution_dir.join("seed.txt")).unwrap(),
        "seed\n"
    );
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
}

#[test]
fn a_locked_missing_registration_fails_without_retrying_forever() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    fixture.commit(&activation);
    assert!(
        fixture
            .git(
                fixture.repository.path(),
                &[
                    "worktree",
                    "lock",
                    activation.execution_dir.to_str().unwrap()
                ]
            )
            .status
            .success()
    );
    std::fs::remove_dir_all(&activation.execution_dir).unwrap();
    fixture.select("vmux/work");
    assert_eq!(fixture.complete(), OperationState::Failed);
    let branch = fixture.git(
        fixture.repository.path(),
        &["rev-parse", "--verify", "refs/heads/vmux/work"],
    );
    assert!(branch.status.success());
}

#[test]
fn restoring_a_persisted_missing_checkout_retains_it_after_cancellation() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    fixture.commit(&activation);
    std::fs::remove_dir_all(&activation.execution_dir).unwrap();
    fixture.restore(&activation.metadata);
    let restored = fixture.finish_creation();
    assert_eq!(restored.execution_dir, activation.execution_dir);
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert_eq!(
        std::fs::read_to_string(restored.execution_dir.join("seed.txt")).unwrap(),
        "seed\n"
    );
}

#[test]
fn recovery_rejects_an_unregistered_missing_path_outside_managed_storage() {
    let mut fixture = CheckoutFixture::new();
    fixture.cancel();
    assert_eq!(fixture.complete(), OperationState::Canceled);
    assert!(
        fixture
            .git(fixture.repository.path(), &["branch", "feature"])
            .status
            .success()
    );
    let outside = vmux_test::TestTempDir::new("vmux-layout-recovery").unwrap();
    let path = outside.path().join("foreign");
    fixture.restore(&TabWorktree {
        repo_root: fixture.repository.path().to_string_lossy().into_owned(),
        checkout_dir: path.to_string_lossy().into_owned(),
        branch: "feature".into(),
        base_ref: "main".into(),
    });
    assert_eq!(fixture.complete(), OperationState::Failed);
    assert!(!path.exists());
}

#[test]
fn restore_rejects_a_changed_branch_without_removing_the_directory() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    fixture.commit(&activation);
    assert!(
        fixture
            .git(&activation.execution_dir, &["switch", "-c", "user-changes"])
            .status
            .success()
    );
    fixture.restore(&activation.metadata);
    assert_eq!(fixture.complete(), OperationState::Failed);
    let branch = fixture.git(&activation.execution_dir, &["branch", "--show-current"]);
    assert!(branch.status.success());
    assert_eq!(
        String::from_utf8(branch.stdout).unwrap().trim(),
        "user-changes"
    );
}

#[test]
fn lost_app_state_restores_journal_ownership_as_retained_canonical_checkouts() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    fixture.restart_and_recover();
    let mut query = fixture
        .app
        .world_mut()
        .query_filtered::<(&Cwd, &lease::Lease), With<lease::Checkout>>();
    let rows: Vec<_> = query.iter(fixture.app.world()).collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0.0, activation.execution_dir);
    assert!(rows[0].1.0 == lease::Phase::Retained);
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

#[test]
fn unreadable_journals_do_not_block_valid_recovery_or_delete_recorded_paths() {
    let mut fixture = CheckoutFixture::new();
    let activation = fixture.finish_creation();
    let invalid = activation
        .execution_dir
        .parent()
        .unwrap()
        .join(".leases/unreadable.json");
    std::fs::write(&invalid, "{incomplete").unwrap();
    fixture.restart_and_recover();
    let mut cursor = bevy_ecs::message::MessageCursor::<CheckoutRecoveryComplete>::default();
    let reports = fixture
        .app
        .world()
        .resource::<Messages<CheckoutRecoveryComplete>>();
    let report = cursor
        .read(reports)
        .find(|report| report.operation == fixture.operation)
        .unwrap();
    assert_eq!(report.imported, 1);
    assert_eq!(report.unreadable, 1);
    assert_eq!(std::fs::read_to_string(&invalid).unwrap(), "{incomplete");
    assert!(activation.execution_dir.join("seed.txt").is_file());
}
