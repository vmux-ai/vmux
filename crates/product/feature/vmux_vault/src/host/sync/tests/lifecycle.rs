#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, TaskPool};
use vmux_ecs::{OperationBundle, OperationRetained, OperationTarget};
use vmux_test::{TestDriver, TestTempDir};

use crate::host::connect::{ConnectActive, ConnectPendingClaim, ConnectRemoteMode};
use crate::host::key::{KeyCanceled, KeyPermissions, KeyPort, LockVault, VaultKey};
use crate::host::process::{ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultWake};
use crate::host::reconcile::{
    ReconcileCounts, ReconcileDone, ReconcileInputs, ReconcilePlugin, ReconcileRoot,
    ReconcileSession, ReconcileSpawning,
};
use crate::storage::{GeneratedRecoveryKey, VaultRecovery, VaultRepositoryPath, VaultSync};

use super::{IsolatedKeyFixture, VaultHarness};

#[test]
fn plaintext_remote_history_is_rejected() {
    let root = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let seed = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote_dir = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    VaultHarness::git(seed.path(), &["init", "-b", "main"]).unwrap();
    VaultHarness::git(seed.path(), &["config", "user.name", "Vmux Test"]).unwrap();
    VaultHarness::git(seed.path(), &["config", "user.email", "vmux@example.com"]).unwrap();
    VaultHarness::git(seed.path(), &["config", "commit.gpgSign", "false"]).unwrap();
    std::fs::write(seed.path().join("settings.ron"), "()\n").unwrap();
    VaultHarness::git(seed.path(), &["add", "--all"]).unwrap();
    VaultHarness::git(seed.path(), &["commit", "-m", "Plaintext"]).unwrap();
    VaultHarness::git(
        seed.path(),
        &["remote", "add", "origin", remote.to_str().unwrap()],
    )
    .unwrap();
    VaultHarness::git(seed.path(), &["push", "-u", "origin", "main"]).unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let mut harness = VaultHarness::new(
        root.path(),
        repo.clone(),
        IsolatedKeyFixture::fixed(root.path().join("keys"), 7),
    );

    let error = harness
        .connect_remote(remote.to_str().unwrap())
        .unwrap_err();
    assert!(error.contains("plaintext"));
    assert!(VaultHarness::git(&repo, &["remote", "get-url", "origin"]).is_err());
}

#[test]
fn existing_vault_uses_the_remote_default_branch() {
    let seed = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let root = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote_dir = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    std::fs::write(seed.path().join("settings.ron"), "(remote: true)\n").unwrap();
    let seed_repo = VaultHarness::prepare_repo(seed.path());
    let mut first = VaultHarness::new(
        seed.path(),
        seed_repo.clone(),
        IsolatedKeyFixture::fixed(seed.path().join("keys"), 8),
    );
    first.initialize().unwrap();
    VaultHarness::git(&seed_repo, &["branch", "--move", "trunk"]).unwrap();
    VaultHarness::git(
        &seed_repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    )
    .unwrap();
    VaultHarness::git(&seed_repo, &["push", "-u", "origin", "trunk"]).unwrap();
    let output = Command::new("git")
        .args([
            "--git-dir",
            remote.to_str().unwrap(),
            "symbolic-ref",
            "HEAD",
            "refs/heads/trunk",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());

    let repo = VaultHarness::prepare_repo(root.path());
    let mut second = VaultHarness::new(
        root.path(),
        repo.clone(),
        IsolatedKeyFixture::fixed(root.path().join("keys"), 8),
    );
    second.connect_remote(remote.to_str().unwrap()).unwrap();

    assert_eq!(
        VaultHarness::git(&repo, &["branch", "--show-current"]).unwrap(),
        "trunk"
    );
    assert_eq!(
        VaultHarness::git(&repo, &["rev-list", "--count", "origin/trunk"]).unwrap(),
        "1"
    );
}

#[test]
fn cloud_folder_creates_an_encrypted_bare_vault_repository() {
    let root = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let cloud = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    std::fs::write(root.path().join("settings.ron"), "()\n").unwrap();
    let mut harness = VaultHarness::new(
        root.path(),
        repo.clone(),
        IsolatedKeyFixture::fixed(root.path().join("keys"), 9),
    );

    let remote = harness.connect_folder(cloud.path()).unwrap();

    assert_eq!(
        VaultHarness::git(&repo, &["remote", "get-url", "origin"]).unwrap(),
        remote
    );
    let output = Command::new("git")
        .args(["--git-dir", &remote, "rev-parse", "--is-bare-repository"])
        .output()
        .unwrap();
    assert_eq!(ProcessOutcome::from_output(output).text().unwrap(), "true");
    let tree = VaultHarness::git(&repo, &["ls-tree", "-r", "--name-only", "origin/main"]).unwrap();
    assert!(!tree.contains("settings.ron"));
}

#[test]
fn recovery_key_unlocks_knowledge_and_tools_on_a_new_device() {
    let first_dir = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    std::fs::create_dir_all(first_dir.path().join("knowledge")).unwrap();
    std::fs::create_dir_all(first_dir.path().join("tools")).unwrap();
    std::fs::write(first_dir.path().join("knowledge/private.md"), "# Private\n").unwrap();
    std::fs::write(
        first_dir.path().join("tools.ron"),
        "(version: 1, packages: {\"homebrew-formula\": [\"ripgrep\"]})\n",
    )
    .unwrap();
    std::fs::write(
        first_dir.path().join("tools/Brewfile"),
        "brew \"ripgrep\"\n",
    )
    .unwrap();
    let first_repo = VaultHarness::prepare_repo(first_dir.path());
    let first_fixture = IsolatedKeyFixture::fixed(first_dir.path().join("keys"), 43);
    let mut first = VaultHarness::new(first_dir.path(), first_repo.clone(), first_fixture);
    first.initialize().unwrap();
    let generated = GeneratedRecoveryKey::generate().unwrap();
    let recovery_key = generated.display().to_string();
    let recovery = VaultRecovery::from_storage(&first.storage);
    let op = first.spawn_base(
        "test.vault.create_recovery",
        KeyPermissions {
            load: true,
            observe: false,
            create: false,
            store: false,
        },
    );
    let port = first.app.world().get::<KeyPort>(op).unwrap().clone();
    let handle = std::thread::spawn(move || recovery.create(generated, &port));
    TestDriver(&mut first.app)
        .drive_until(Duration::from_secs(5), |_| handle.is_finished())
        .unwrap();
    handle.join().unwrap().unwrap();
    first.app.world_mut().despawn(op);

    let remote_dir = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    VaultHarness::git(
        &first_repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    )
    .unwrap();
    VaultHarness::git(&first_repo, &["push", "-u", "origin", "main"]).unwrap();

    let second_dir = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let second_repo = VaultHarness::prepare_repo(second_dir.path());
    let second_fixture = IsolatedKeyFixture::empty(second_dir.path().join("keys"));
    let mut second = VaultHarness::new(second_dir.path(), second_repo, second_fixture.clone());
    second.connect_remote(remote.to_str().unwrap()).unwrap();
    assert!(!second_dir.path().join("knowledge/private.md").exists());

    second.unlock_recovery(&recovery_key).unwrap();
    assert_eq!(
        std::fs::read_to_string(second_dir.path().join("knowledge/private.md")).unwrap(),
        "# Private\n"
    );
    assert_eq!(
        std::fs::read_to_string(second_dir.path().join("tools/Brewfile")).unwrap(),
        "brew \"ripgrep\"\n"
    );
    assert_eq!(
        second_fixture.stored_bytes().as_deref(),
        Some(&[43; 32][..])
    );
    assert!(
        second
            .unlock_recovery(
                "vmux-0000-0000-0000-0000-0000-0000-0000-0000-0000-0000-0000-0000-0000-0000-0000-0000"
            )
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn sync_retries_exactly_twice_on_remote_change_refusal() {
    let root = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote_dir = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    std::fs::write(root.path().join("settings.ron"), "(v: 1)\n").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let mut harness = VaultHarness::new(
        root.path(),
        repo,
        IsolatedKeyFixture::fixed(root.path().join("keys"), 21),
    );
    harness.connect_remote(remote.to_str().unwrap()).unwrap();

    let count_file = remote_dir.path().join("push-count");
    let hook_path = remote.join("hooks/pre-receive");
    let script = format!(
        "#!/bin/sh\nc=0\nif [ -f '{0}' ]; then c=$(cat '{0}'); fi\nc=$((c+1))\necho $c > '{0}'\nif [ $c -le 2 ]; then echo 'rejected: non-fast-forward' >&2; exit 1; fi\nexit 0\n",
        count_file.display()
    );
    std::fs::write(&hook_path, script).unwrap();
    std::fs::set_permissions(&hook_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    std::fs::write(root.path().join("settings.ron"), "(v: 2)\n").unwrap();
    harness.sync().unwrap();
    assert_eq!(std::fs::read_to_string(&count_file).unwrap().trim(), "3");

    let count_file_fail = remote_dir.path().join("push-count-fail");
    let fail_script = format!(
        "#!/bin/sh\nc=0\nif [ -f '{0}' ]; then c=$(cat '{0}'); fi\nc=$((c+1))\necho $c > '{0}'\necho 'rejected: fetch first' >&2\nexit 1\n",
        count_file_fail.display()
    );
    std::fs::write(&hook_path, fail_script).unwrap();
    std::fs::set_permissions(&hook_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    std::fs::write(root.path().join("settings.ron"), "(v: 3)\n").unwrap();
    let error = harness.sync().unwrap_err();
    assert_eq!(error, "Vault remote kept changing during sync");
    assert_eq!(
        std::fs::read_to_string(&count_file_fail).unwrap().trim(),
        "3"
    );
}

#[cfg(unix)]
#[test]
fn fatal_push_refusal_does_not_retry() {
    let root = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote_dir = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    std::fs::write(root.path().join("settings.ron"), "(v: 1)\n").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let mut harness = VaultHarness::new(
        root.path(),
        repo,
        IsolatedKeyFixture::fixed(root.path().join("keys"), 22),
    );
    harness.connect_remote(remote.to_str().unwrap()).unwrap();

    let count_file = remote_dir.path().join("fatal-count");
    let hook_path = remote.join("hooks/pre-receive");
    let script = format!(
        "#!/bin/sh\nc=0\nif [ -f '{0}' ]; then c=$(cat '{0}'); fi\nc=$((c+1))\necho $c > '{0}'\necho 'authentication permission denied' >&2\nexit 1\n",
        count_file.display()
    );
    std::fs::write(&hook_path, script).unwrap();
    std::fs::set_permissions(&hook_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    std::fs::write(root.path().join("settings.ron"), "(v: 2)\n").unwrap();
    let error = harness.sync().unwrap_err();
    assert!(error.contains("permission denied"));
    assert_eq!(std::fs::read_to_string(&count_file).unwrap().trim(), "1");
}

#[test]
fn concurrent_local_edit_is_preserved_without_overwrite() {
    IoTaskPool::get_or_init(TaskPool::new);
    let root = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let target_path = root.path().join("settings.ron");
    std::fs::write(&target_path, "(v: 1)\n").unwrap();
    let local_captured = VaultSync(root.path()).collect().unwrap();
    let baseline = local_captured.clone();
    let mut remote = local_captured.clone();
    remote.insert(
        "settings.ron".to_string(),
        remote["settings.ron"].with_data(b"(v: 99)\n".to_vec()),
    );
    std::fs::write(&target_path, "(user_edit: true, long_content: 12345)\n").unwrap();

    let mut app = App::new();
    app.add_plugins(ReconcilePlugin);
    let owner = app.world_mut().spawn_empty().id();
    let session = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("vault.reconcile")
                .unwrap()
                .running(),
            OperationRetained,
            OperationTarget::new(owner),
            ReconcileSession,
            ReconcileRoot(root.path().to_path_buf()),
            VaultWake(None),
            ReconcileInputs {
                baseline,
                local: local_captured,
                remote,
            },
            ReconcileCounts::default(),
            ReconcileSpawning,
        ))
        .id();
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world.get::<ReconcileDone>(session).is_some()
        })
        .unwrap();
    let result = app.world().get::<ReconcileDone>(session).unwrap().0.clone();
    assert!(result.unwrap_err().contains("changed during sync"));
    assert_eq!(
        std::fs::read_to_string(&target_path).unwrap(),
        "(user_edit: true, long_content: 12345)\n"
    );
}

#[test]
fn stale_origin_compensation_leaves_replacement_origin_intact() {
    let root = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    VaultHarness::git(&repo, &["remote", "add", "origin", "/previous/origin.git"]).unwrap();
    let mut harness = VaultHarness::new(
        root.path(),
        repo.clone(),
        IsolatedKeyFixture::fixed(root.path().join("keys"), 24),
    );
    let missing_remote = root.path().join("nonexistent-remote.git");
    let error = harness
        .connect_remote(missing_remote.to_str().unwrap())
        .unwrap_err();
    assert!(!error.is_empty());
    assert_eq!(
        VaultHarness::git(&repo, &["remote", "get-url", "origin"]).unwrap(),
        "/previous/origin.git"
    );

    let seed = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote_dir = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    VaultHarness::git(seed.path(), &["init", "-b", "main"]).unwrap();
    VaultHarness::git(seed.path(), &["config", "user.name", "Vmux Test"]).unwrap();
    VaultHarness::git(seed.path(), &["config", "user.email", "vmux@example.com"]).unwrap();
    VaultHarness::git(seed.path(), &["config", "commit.gpgSign", "false"]).unwrap();
    std::fs::write(seed.path().join("plaintext.txt"), "bad\n").unwrap();
    VaultHarness::git(seed.path(), &["add", "--all"]).unwrap();
    VaultHarness::git(seed.path(), &["commit", "-m", "Bad"]).unwrap();
    VaultHarness::git(
        seed.path(),
        &["remote", "add", "origin", remote.to_str().unwrap()],
    )
    .unwrap();
    VaultHarness::git(seed.path(), &["push", "-u", "origin", "main"]).unwrap();

    let op = harness.spawn_base(
        "test.vault.stale_comp",
        KeyPermissions {
            load: true,
            observe: false,
            create: true,
            store: true,
        },
    );
    harness.app.world_mut().entity_mut(op).insert((
        ConnectActive,
        ConnectRemoteMode(remote.to_string_lossy().into_owned()),
        ConnectPendingClaim,
    ));
    let mut replaced = false;
    TestDriver(&mut harness.app)
        .drive_until(Duration::from_secs(10), |world| {
            if !replaced
                && VaultHarness::git(&repo, &["remote", "get-url", "origin"])
                    .ok()
                    .as_deref()
                    == Some(remote.to_string_lossy().as_ref())
            {
                VaultHarness::git(&repo, &["remote", "set-url", "origin", "/newer/owner.git"])
                    .unwrap();
                replaced = true;
            }
            world.get::<VaultOperationOutcome>(op).is_some()
        })
        .unwrap();
    let outcome = harness
        .app
        .world_mut()
        .entity_mut(op)
        .take::<VaultOperationOutcome>()
        .unwrap()
        .0;
    assert!(replaced);
    assert!(outcome.is_err());
    assert_eq!(
        VaultHarness::git(&repo, &["remote", "get-url", "origin"]).unwrap(),
        "/newer/owner.git"
    );
}

#[test]
fn canceled_before_claim_never_runs_sync() {
    let root = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let mut harness = VaultHarness::new(
        root.path(),
        repo,
        IsolatedKeyFixture::fixed(root.path().join("keys"), 25),
    );
    let op = harness.spawn_sync_op();
    harness
        .app
        .world()
        .get::<KeyCanceled>(op)
        .unwrap()
        .0
        .store(true, Ordering::Release);
    let error = harness.run_until_outcome(op).unwrap_err();
    assert!(error.contains("canceled"));
}

#[test]
fn durable_local_state_failure_is_never_acknowledged_as_success() {
    let root = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote_dir = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    std::fs::write(root.path().join("settings.ron"), "(v: 1)\n").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let mut harness = VaultHarness::new(
        root.path(),
        repo.clone(),
        IsolatedKeyFixture::fixed(root.path().join("keys"), 26),
    );
    harness.connect_remote(remote.to_str().unwrap()).unwrap();
    let state_path = VaultRepositoryPath::at(&repo).state_path();
    std::fs::remove_file(&state_path).unwrap();
    std::fs::create_dir(&state_path).unwrap();
    std::fs::write(root.path().join("settings.ron"), "(v: 2)\n").unwrap();

    assert!(harness.sync().is_err());
}

#[test]
fn locking_vault_mid_sync_refuses_replacement_and_drains() {
    let root = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote_dir = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    std::fs::write(root.path().join("settings.ron"), "(v: 1)\n").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let mut harness = VaultHarness::new(
        root.path(),
        repo,
        IsolatedKeyFixture::fixed(root.path().join("keys"), 27),
    );
    harness.connect_remote(remote.to_str().unwrap()).unwrap();
    std::fs::write(root.path().join("settings.ron"), "(v: 2)\n").unwrap();
    let op = harness.spawn_sync_op();
    let owner = harness
        .app
        .world_mut()
        .query_filtered::<Entity, With<VaultKey>>()
        .single(harness.app.world())
        .unwrap();
    harness.app.world_mut().write_message(LockVault(owner));
    let error = harness.run_until_outcome(op).unwrap_err();
    assert!(!error.is_empty());
}

#[test]
fn concurrent_sync_operations_serialize_on_repo_claim() {
    let root = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote_dir = TestTempDir::new("vmux-vault-lifecycle").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    std::fs::write(root.path().join("settings.ron"), "(v: 1)\n").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let mut harness = VaultHarness::new(
        root.path(),
        repo,
        IsolatedKeyFixture::fixed(root.path().join("keys"), 28),
    );
    harness.connect_remote(remote.to_str().unwrap()).unwrap();
    std::fs::write(root.path().join("settings.ron"), "(v: 2)\n").unwrap();
    let first = harness.spawn_sync_op();
    let second = harness.spawn_sync_op();
    harness.app.update();
    let claims = harness
        .app
        .world_mut()
        .query::<&RepoClaim>()
        .iter(harness.app.world())
        .count();
    assert_eq!(claims, 1);
    assert!(harness.run_until_outcome(first).is_ok());
    assert!(harness.run_until_outcome(second).is_ok());
}
