use std::collections::BTreeMap;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use super::{IsolatedKeyFixture, VaultHarness};
use crate::storage::{INDEX_FILE, MANIFEST_FILE, RemoteManifest, VaultRepositoryPath};
use vmux_test::TempDir;

#[test]
fn initialization_commits_only_encrypted_paths_and_content() {
    let root = TempDir::new("vmux-vault-merge").unwrap();
    fs::create_dir_all(root.path().join("knowledge")).unwrap();
    fs::create_dir_all(root.path().join("workspace/project")).unwrap();
    fs::write(root.path().join("settings.ron"), "(secret: true)\n").unwrap();
    fs::write(root.path().join("knowledge/private.md"), "# Private\n").unwrap();
    fs::write(
        root.path().join("workspace/project/secret.txt"),
        "ignored\n",
    )
    .unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let fixture = IsolatedKeyFixture::fixed(root.path().join("keys"), 3);
    let mut harness = VaultHarness::new(root.path(), repo.clone(), fixture);

    harness.initialize().unwrap();

    let tree = VaultHarness::git(&repo, &["ls-tree", "-r", "--name-only", "HEAD"]).unwrap();
    assert!(tree.lines().any(|p| p == MANIFEST_FILE));
    assert!(tree.lines().any(|p| p == INDEX_FILE));
    assert!(tree.lines().any(|p| p.starts_with("objects/")));
    assert!(!tree.contains("settings.ron"));
    assert!(!tree.contains("private.md"));
    let bytes = fs::read(repo.join(INDEX_FILE)).unwrap();
    assert!(!bytes.windows(7).any(|w| w == b"Private"));
    let mut files = BTreeMap::new();
    RemoteManifest::try_from((
        &VaultRepositoryPath::from(repo.as_path()),
        &[3; 32][..],
        &mut files,
    ))
    .unwrap();
    assert_eq!(files["settings.ron"].data, b"(secret: true)\n");
    assert_eq!(files["knowledge/private.md"].data, b"# Private\n");
    assert!(!files.contains_key("workspace/project/secret.txt"));
}

#[test]
fn initialization_rejects_unencrypted_staging_files() {
    let root = TempDir::new("vmux-vault-merge").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    fs::write(repo.join("plaintext.txt"), "secret\n").unwrap();
    let fixture = IsolatedKeyFixture::fixed(root.path().join("keys"), 11);
    let mut harness = VaultHarness::new(root.path(), repo.clone(), fixture);

    let error = harness.initialize().unwrap_err();
    assert!(error.contains("unencrypted"));
    assert!(VaultHarness::git(&repo, &["rev-parse", "--verify", "HEAD"]).is_err());
}

#[test]
fn empty_remote_receives_encrypted_initial_and_followup_syncs() {
    let root = TempDir::new("vmux-vault-merge").unwrap();
    let remote_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    fs::write(root.path().join("settings.ron"), "()\n").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let fixture = IsolatedKeyFixture::fixed(root.path().join("keys"), 4);
    let mut harness = VaultHarness::new(root.path(), repo.clone(), fixture);

    harness.connect_remote(remote.to_str().unwrap()).unwrap();
    fs::write(root.path().join("settings.ron"), "(changed: true)\n").unwrap();
    harness.sync().unwrap();

    assert_eq!(
        VaultHarness::git(&repo, &["rev-list", "--count", "origin/main"]).unwrap(),
        "2"
    );
    let tree = VaultHarness::git(&repo, &["ls-tree", "-r", "--name-only", "origin/main"]).unwrap();
    assert!(!tree.contains("settings.ron"));
}

#[test]
fn stale_encrypted_commit_is_discarded_and_regenerated_from_plaintext() {
    let root = TempDir::new("vmux-vault-merge").unwrap();
    let remote_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    let path = root.path().join("settings.ron");
    fs::write(&path, "(value: 1)\n").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let fixture = IsolatedKeyFixture::fixed(root.path().join("keys"), 15);
    let mut harness = VaultHarness::new(root.path(), repo.clone(), fixture);
    harness.connect_remote(remote.to_str().unwrap()).unwrap();
    fs::write(&path, "(value: 2)\n").unwrap();
    fs::write(repo.join(INDEX_FILE), b"stale encrypted commit").unwrap();
    VaultHarness::git(&repo, &["add", INDEX_FILE]).unwrap();
    VaultHarness::git(&repo, &["commit", "-m", "Stale local snapshot"]).unwrap();

    harness.sync().unwrap();

    let mut files = BTreeMap::new();
    RemoteManifest::try_from((
        &VaultRepositoryPath::from(repo.as_path()),
        &[15; 32][..],
        &mut files,
    ))
    .unwrap();
    assert_eq!(files["settings.ron"].data, b"(value: 2)\n");
    assert_eq!(
        VaultHarness::git(&repo, &["status", "--short"]).unwrap(),
        ""
    );
}

#[test]
fn existing_encrypted_vault_merges_non_conflicting_local_files() {
    let seed = TempDir::new("vmux-vault-merge").unwrap();
    let root = TempDir::new("vmux-vault-merge").unwrap();
    let remote_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    fs::write(seed.path().join("settings.ron"), "(remote: true)\n").unwrap();
    let seed_repo = VaultHarness::prepare_repo(seed.path());
    let mut first = VaultHarness::new(
        seed.path(),
        seed_repo,
        IsolatedKeyFixture::fixed(seed.path().join("keys"), 5),
    );
    first.connect_remote(remote.to_str().unwrap()).unwrap();

    fs::create_dir_all(root.path().join("knowledge")).unwrap();
    fs::write(root.path().join("knowledge/local.md"), "# Local\n").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let mut second = VaultHarness::new(
        root.path(),
        repo.clone(),
        IsolatedKeyFixture::fixed(root.path().join("keys"), 5),
    );
    second.connect_remote(remote.to_str().unwrap()).unwrap();

    assert_eq!(
        fs::read_to_string(root.path().join("settings.ron")).unwrap(),
        "(remote: true)\n"
    );
    let mut files = BTreeMap::new();
    RemoteManifest::try_from((
        &VaultRepositoryPath::from(repo.as_path()),
        &[5; 32][..],
        &mut files,
    ))
    .unwrap();
    assert!(files.contains_key("settings.ron"));
    assert!(files.contains_key("knowledge/local.md"));
}

#[test]
fn existing_encrypted_vault_merges_structured_files_by_key() {
    let seed = TempDir::new("vmux-vault-merge").unwrap();
    let root = TempDir::new("vmux-vault-merge").unwrap();
    let remote_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    fs::write(seed.path().join("settings.ron"), "(remote: true)\n").unwrap();
    let seed_repo = VaultHarness::prepare_repo(seed.path());
    let mut first = VaultHarness::new(
        seed.path(),
        seed_repo,
        IsolatedKeyFixture::fixed(seed.path().join("keys"), 6),
    );
    first.connect_remote(remote.to_str().unwrap()).unwrap();

    fs::write(root.path().join("settings.ron"), "(local: true)\n").unwrap();
    let repo = VaultHarness::prepare_repo(root.path());
    let mut second = VaultHarness::new(
        root.path(),
        repo,
        IsolatedKeyFixture::fixed(root.path().join("keys"), 6),
    );
    second.connect_remote(remote.to_str().unwrap()).unwrap();

    let source = fs::read_to_string(root.path().join("settings.ron")).unwrap();
    let ron::Value::Map(settings) = ron::from_str::<ron::Value>(&source).unwrap() else {
        panic!("settings must remain a RON map");
    };
    assert_eq!(
        settings
            .iter()
            .find_map(|(k, v)| { (*k == ron::Value::String("local".to_string())).then_some(v) }),
        Some(&ron::Value::Bool(true))
    );
    assert_eq!(
        settings
            .iter()
            .find_map(|(k, v)| { (*k == ron::Value::String("remote".to_string())).then_some(v) }),
        Some(&ron::Value::Bool(true))
    );
}

#[test]
fn same_structured_key_prefers_the_local_value() {
    let first_dir = TempDir::new("vmux-vault-merge").unwrap();
    let second_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    fs::write(first_dir.path().join("settings.ron"), "(value: 1)\n").unwrap();
    let first_repo = VaultHarness::prepare_repo(first_dir.path());
    let mut first = VaultHarness::new(
        first_dir.path(),
        first_repo,
        IsolatedKeyFixture::fixed(first_dir.path().join("keys"), 10),
    );
    first.connect_remote(remote.to_str().unwrap()).unwrap();

    let second_repo = VaultHarness::prepare_repo(second_dir.path());
    let mut second = VaultHarness::new(
        second_dir.path(),
        second_repo,
        IsolatedKeyFixture::fixed(second_dir.path().join("keys"), 10),
    );
    second.connect_remote(remote.to_str().unwrap()).unwrap();

    fs::write(first_dir.path().join("settings.ron"), "(value: 2)\n").unwrap();
    first.sync().unwrap();
    fs::write(second_dir.path().join("settings.ron"), "(value: 3)\n").unwrap();

    let result = second.sync().unwrap();
    second.sync().unwrap();

    assert!(result.contains("automatic merge"));
    let source = fs::read_to_string(second_dir.path().join("settings.ron")).unwrap();
    let ron::Value::Map(settings) = ron::from_str::<ron::Value>(&source).unwrap() else {
        panic!("settings must remain a RON map");
    };
    let value = settings
        .iter()
        .find_map(|(k, v)| (*k == ron::Value::String("value".to_string())).then_some(v))
        .cloned()
        .unwrap()
        .into_rust::<i64>()
        .unwrap();
    assert_eq!(value, 3);
}

#[test]
fn markdown_changes_from_two_devices_merge_automatically() {
    let first_dir = TempDir::new("vmux-vault-merge").unwrap();
    let second_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    fs::create_dir_all(first_dir.path().join("knowledge")).unwrap();
    fs::write(
        first_dir.path().join("knowledge/note.md"),
        "# Note\n\nAlpha\n\nOmega\n",
    )
    .unwrap();
    let first_repo = VaultHarness::prepare_repo(first_dir.path());
    let mut first = VaultHarness::new(
        first_dir.path(),
        first_repo,
        IsolatedKeyFixture::fixed(first_dir.path().join("keys"), 12),
    );
    first.connect_remote(remote.to_str().unwrap()).unwrap();

    let second_repo = VaultHarness::prepare_repo(second_dir.path());
    let mut second = VaultHarness::new(
        second_dir.path(),
        second_repo,
        IsolatedKeyFixture::fixed(second_dir.path().join("keys"), 12),
    );
    second.connect_remote(remote.to_str().unwrap()).unwrap();

    fs::write(
        first_dir.path().join("knowledge/note.md"),
        "# Note\n\nAlpha from first\n\nOmega\n",
    )
    .unwrap();
    first.sync().unwrap();
    fs::write(
        second_dir.path().join("knowledge/note.md"),
        "# Note\n\nAlpha\n\nOmega from second\n",
    )
    .unwrap();

    let result = second.sync().unwrap();
    assert!(result.contains("automatic merge"));
    assert_eq!(
        fs::read_to_string(second_dir.path().join("knowledge/note.md")).unwrap(),
        "# Note\n\nAlpha from first\n\nOmega from second\n"
    );
}

#[test]
fn toml_changes_from_two_devices_merge_by_key() {
    let first_dir = TempDir::new("vmux-vault-merge").unwrap();
    let second_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    fs::create_dir_all(first_dir.path().join("external")).unwrap();
    fs::write(
        first_dir.path().join("external/sample.toml"),
        "[values]\nfirst = 1\nsecond = 1\n",
    )
    .unwrap();
    let first_repo = VaultHarness::prepare_repo(first_dir.path());
    let mut first = VaultHarness::new(
        first_dir.path(),
        first_repo,
        IsolatedKeyFixture::fixed(first_dir.path().join("keys"), 13),
    );
    first.connect_remote(remote.to_str().unwrap()).unwrap();

    let second_repo = VaultHarness::prepare_repo(second_dir.path());
    let mut second = VaultHarness::new(
        second_dir.path(),
        second_repo,
        IsolatedKeyFixture::fixed(second_dir.path().join("keys"), 13),
    );
    second.connect_remote(remote.to_str().unwrap()).unwrap();

    fs::write(
        first_dir.path().join("external/sample.toml"),
        "[values]\nfirst = 2\nsecond = 1\n",
    )
    .unwrap();
    first.sync().unwrap();
    fs::write(
        second_dir.path().join("external/sample.toml"),
        "[values]\nfirst = 1\nsecond = 2\n",
    )
    .unwrap();

    second.sync().unwrap();
    let merged = toml::from_str::<toml::Value>(
        &fs::read_to_string(second_dir.path().join("external/sample.toml")).unwrap(),
    )
    .unwrap();
    assert_eq!(merged["values"]["first"].as_integer(), Some(2));
    assert_eq!(merged["values"]["second"].as_integer(), Some(2));
}

#[test]
fn opaque_conflicts_keep_remote_and_create_one_local_copy() {
    let first_dir = TempDir::new("vmux-vault-merge").unwrap();
    let second_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    fs::create_dir_all(first_dir.path().join("knowledge")).unwrap();
    fs::write(first_dir.path().join("knowledge/data.bin"), b"baseline").unwrap();
    let first_repo = VaultHarness::prepare_repo(first_dir.path());
    let mut first = VaultHarness::new(
        first_dir.path(),
        first_repo,
        IsolatedKeyFixture::fixed(first_dir.path().join("keys"), 14),
    );
    first.connect_remote(remote.to_str().unwrap()).unwrap();

    let second_repo = VaultHarness::prepare_repo(second_dir.path());
    let mut second = VaultHarness::new(
        second_dir.path(),
        second_repo,
        IsolatedKeyFixture::fixed(second_dir.path().join("keys"), 14),
    );
    second.connect_remote(remote.to_str().unwrap()).unwrap();

    fs::write(first_dir.path().join("knowledge/data.bin"), b"remote").unwrap();
    first.sync().unwrap();
    fs::write(second_dir.path().join("knowledge/data.bin"), b"local").unwrap();

    let result = second.sync().unwrap();
    second.sync().unwrap();

    assert!(result.contains("1 conflicted copy"));
    assert_eq!(
        fs::read(second_dir.path().join("knowledge/data.bin")).unwrap(),
        b"remote"
    );
    let copies: Vec<_> = fs::read_dir(second_dir.path().join("knowledge"))
        .unwrap()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with("data (Conflicted copy ") && name.ends_with(".bin")
        })
        .collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(fs::read(copies[0].path()).unwrap(), b"local");
}

#[cfg(unix)]
#[test]
fn reconcile_advances_persisted_baseline_before_push_failure() {
    let first_dir = TempDir::new("vmux-vault-merge").unwrap();
    let second_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    fs::create_dir_all(first_dir.path().join("knowledge")).unwrap();
    fs::write(first_dir.path().join("settings.ron"), "(a: 1, b: 1)\n").unwrap();
    fs::write(first_dir.path().join("knowledge/old.md"), "old\n").unwrap();
    let first_repo = VaultHarness::prepare_repo(first_dir.path());
    let mut first = VaultHarness::new(
        first_dir.path(),
        first_repo,
        IsolatedKeyFixture::fixed(first_dir.path().join("keys"), 31),
    );
    first.connect_remote(remote.to_str().unwrap()).unwrap();

    let second_repo = VaultHarness::prepare_repo(second_dir.path());
    let mut second = VaultHarness::new(
        second_dir.path(),
        second_repo,
        IsolatedKeyFixture::fixed(second_dir.path().join("keys"), 31),
    );
    second.connect_remote(remote.to_str().unwrap()).unwrap();

    fs::write(first_dir.path().join("settings.ron"), "(a: 2, b: 1)\n").unwrap();
    first.sync().unwrap();

    let hook_path = remote.join("hooks/pre-receive");
    fs::write(
        &hook_path,
        "#!/bin/sh\necho 'permission denied' >&2\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&hook_path, fs::Permissions::from_mode(0o755)).unwrap();

    fs::create_dir_all(second_dir.path().join("knowledge")).unwrap();
    fs::write(second_dir.path().join("knowledge/local.md"), "local\n").unwrap();
    assert!(second.sync().is_err());

    fs::remove_file(&hook_path).unwrap();
    fs::write(first_dir.path().join("settings.ron"), "(a: 3, b: 1)\n").unwrap();
    fs::remove_file(first_dir.path().join("knowledge/old.md")).unwrap();
    first.sync().unwrap();

    second.sync().unwrap();

    let source = fs::read_to_string(second_dir.path().join("settings.ron")).unwrap();
    let ron::Value::Map(settings) = ron::from_str::<ron::Value>(&source).unwrap() else {
        panic!("settings must remain a RON map");
    };
    let a = settings
        .iter()
        .find_map(|(k, v)| (*k == ron::Value::String("a".to_string())).then_some(v))
        .cloned()
        .unwrap()
        .into_rust::<i64>()
        .unwrap();
    assert_eq!(a, 3);
    assert!(!second_dir.path().join("knowledge/old.md").exists());
    assert_eq!(
        fs::read_to_string(second_dir.path().join("knowledge/local.md")).unwrap(),
        "local\n"
    );
}

#[cfg(unix)]
#[test]
fn reconcile_advances_in_memory_baseline_across_push_retry() {
    let first_dir = TempDir::new("vmux-vault-merge").unwrap();
    let second_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote_dir = TempDir::new("vmux-vault-merge").unwrap();
    let remote = remote_dir.path().join("vault.git");
    VaultHarness::create_bare(&remote);
    fs::create_dir_all(first_dir.path().join("knowledge")).unwrap();
    fs::write(first_dir.path().join("settings.ron"), "(a: 1, b: 1)\n").unwrap();
    fs::write(first_dir.path().join("knowledge/old.md"), "old\n").unwrap();
    let first_repo = VaultHarness::prepare_repo(first_dir.path());
    let mut first = VaultHarness::new(
        first_dir.path(),
        first_repo,
        IsolatedKeyFixture::fixed(first_dir.path().join("keys"), 32),
    );
    first.connect_remote(remote.to_str().unwrap()).unwrap();

    let second_repo = VaultHarness::prepare_repo(second_dir.path());
    let mut second = VaultHarness::new(
        second_dir.path(),
        second_repo,
        IsolatedKeyFixture::fixed(second_dir.path().join("keys"), 32),
    );
    second.connect_remote(remote.to_str().unwrap()).unwrap();

    fs::write(first_dir.path().join("settings.ron"), "(a: 2, b: 1)\n").unwrap();
    first.sync().unwrap();
    let r1_rev = VaultHarness::git(&remote, &["rev-parse", "refs/heads/main"]).unwrap();

    fs::write(first_dir.path().join("settings.ron"), "(a: 3, b: 1)\n").unwrap();
    fs::remove_file(first_dir.path().join("knowledge/old.md")).unwrap();
    first.sync().unwrap();
    let r2_rev = VaultHarness::git(&remote, &["rev-parse", "refs/heads/main"]).unwrap();

    VaultHarness::git(&remote, &["update-ref", "refs/heads/main", r1_rev.trim()]).unwrap();

    let count_file = remote_dir.path().join("retry-count");
    let hook_path = remote.join("hooks/pre-receive");
    let script = format!(
        "#!/bin/sh\nc=0\nif [ -f '{0}' ]; then c=$(cat '{0}'); fi\nc=$((c+1))\necho $c > '{0}'\nif [ $c -eq 1 ]; then env -u GIT_QUARANTINE_PATH -u GIT_OBJECT_DIRECTORY -u GIT_ALTERNATE_OBJECT_DIRECTORIES git --git-dir '{2}' update-ref refs/heads/main '{1}'; echo 'rejected: non-fast-forward' >&2; exit 1; fi\nexit 0\n",
        count_file.display(),
        r2_rev.trim(),
        remote.display()
    );
    fs::write(&hook_path, script).unwrap();
    fs::set_permissions(&hook_path, fs::Permissions::from_mode(0o755)).unwrap();

    fs::create_dir_all(second_dir.path().join("knowledge")).unwrap();
    fs::write(second_dir.path().join("knowledge/local.md"), "local\n").unwrap();
    second.sync().unwrap();
    assert_eq!(fs::read_to_string(&count_file).unwrap().trim(), "2");

    let source = fs::read_to_string(second_dir.path().join("settings.ron")).unwrap();
    let ron::Value::Map(settings) = ron::from_str::<ron::Value>(&source).unwrap() else {
        panic!("settings must remain a RON map");
    };
    let a = settings
        .iter()
        .find_map(|(k, v)| (*k == ron::Value::String("a".to_string())).then_some(v))
        .cloned()
        .unwrap()
        .into_rust::<i64>()
        .unwrap();
    assert_eq!(a, 3);
    assert!(!second_dir.path().join("knowledge/old.md").exists());
    assert_eq!(
        fs::read_to_string(second_dir.path().join("knowledge/local.md")).unwrap(),
        "local\n"
    );
}
