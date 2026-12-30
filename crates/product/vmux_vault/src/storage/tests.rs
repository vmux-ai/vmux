use super::connect::*;
use super::recovery::*;
use super::repository::*;
use super::snapshot::*;
use super::status::*;
use super::*;
use bevy_tasks::futures_lite::future::block_on;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::Duration;
use vmux_test::TempDir;
use zeroize::Zeroizing;

#[test]
fn agent_status_reports_provider_and_pending_sync() {
    let status = VaultStatus {
        root: "/Users/test/.vmux".into(),
        initialized: true,
        encrypted: true,
        unlocked: true,
        recovery_enabled: true,
        remote: "https://github.com/vmux-ai/vault.git".into(),
        branch: "main".into(),
        dirty: 2,
        ahead: 1,
        behind: 0,
        ..Default::default()
    };
    let status = crate::state::VaultStatusSnapshot::from(&status);

    assert!(status.connected);
    assert!(status.encrypted);
    assert!(status.unlocked);
    assert!(status.recovery_key);
    assert!(status.automatic_backup);
    assert_eq!(status.provider, Some(crate::state::VaultProvider::Github));
    assert_eq!(
        status.remote.as_deref(),
        Some("https://github.com/vmux-ai/vault.git")
    );
    assert_eq!(status.local_changes, 2);
    assert_eq!(status.ahead, 1);
    assert!(status.sync_needed);
    let encoded = serde_json::to_string(&status).unwrap();
    let decoded: crate::state::VaultStatusSnapshot = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, status);
}

#[test]
fn agent_status_matches_github_hosts_exactly() {
    for (remote, provider) in [
        (
            "git@github.com:vmux-ai/vault.git",
            crate::state::VaultProvider::Github,
        ),
        (
            "https://notgithub.com/vmux-ai/vault.git",
            crate::state::VaultProvider::Git,
        ),
        (
            "/Volumes/github.com/vault.git",
            crate::state::VaultProvider::CloudFolder,
        ),
    ] {
        let status = VaultStatus {
            initialized: true,
            remote: remote.to_string(),
            ..VaultStatus::default()
        };
        assert_eq!(
            crate::state::VaultStatusSnapshot::from(&status).provider,
            Some(provider)
        );
    }
}

#[test]
fn agent_status_removes_remote_url_credentials() {
    let status = VaultStatus {
        initialized: true,
        remote: "https://user:secret@github.com/vmux-ai/vault.git".to_string(),
        ..VaultStatus::default()
    };
    let status = crate::state::VaultStatusSnapshot::from(&status);

    assert_eq!(status.provider, Some(crate::state::VaultProvider::Github));
    assert_eq!(
        status.remote.as_deref(),
        Some("https://github.com/vmux-ai/vault.git")
    );
    assert!(!serde_json::to_string(&status).unwrap().contains("secret"));
}

#[test]
fn agent_status_omits_an_unparseable_remote_url() {
    let status = VaultStatus {
        initialized: true,
        remote: "https://user:secret@[".to_string(),
        ..VaultStatus::default()
    };
    let status = crate::state::VaultStatusSnapshot::from(&status);

    assert!(!status.connected);
    assert!(status.remote.is_none());
    assert!(!serde_json::to_string(&status).unwrap().contains("secret"));
}

#[test]
fn generated_recovery_keys_are_independent_and_parseable() {
    let key = GeneratedRecoveryKey::try_from(()).unwrap();
    let displayed = Zeroizing::<String>::from(&key);
    assert!(
        GeneratedRecoveryKey::try_from(displayed.as_str()).is_ok(),
        "the displayed form has to be the one the unlock path parses back"
    );

    let again = GeneratedRecoveryKey::try_from(()).unwrap();
    assert_ne!(
        *displayed,
        *Zeroizing::<String>::from(&again),
        "each draw must be independent"
    );
}

struct FixedKeyStore {
    key: Vec<u8>,
}

impl FixedKeyStore {
    fn new(byte: u8) -> Self {
        Self {
            key: vec![byte; KEY_LEN],
        }
    }

    fn status(&self, root: &Path, repository: &Path) -> VaultStatus {
        VaultStatus::from((root, repository, |vault_id: &str| self.load(vault_id)))
    }

    fn load(&self, _vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        Ok(Zeroizing::new(self.key.clone()))
    }

    fn repository(root: &Path) -> PathBuf {
        root.join(".vmux-vault")
    }

    fn run_git(root: &Path, args: &[&str]) -> Result<String, String> {
        String::try_from(GitRepository {
            root: root.to_path_buf(),
            args: args.iter().map(|arg| (*arg).to_string()).collect(),
        })
    }

    fn commit_all(root: &Path, message: &str) -> Result<(), String> {
        Self::run_git(root, &["add", "--all"])?;
        if Self::run_git(root, &["status", "--porcelain"])?.is_empty() {
            return Ok(());
        }
        Self::run_git(
            root,
            &["-c", "commit.gpgSign=false", "commit", "-m", message],
        )?;
        Ok(())
    }

    fn configure_identity(root: &Path) {
        Self::run_git(root, &["config", "user.name", "Vmux Test"]).unwrap();
        Self::run_git(root, &["config", "user.email", "vmux@example.com"]).unwrap();
        Self::run_git(root, &["config", "commit.gpgSign", "false"]).unwrap();
    }

    fn prepare_repository(root: &Path) -> PathBuf {
        let repository = Self::repository(root);
        <()>::try_from(VaultRepositoryPath::from(repository.as_path())).unwrap();
        Self::configure_identity(&repository);
        repository
    }
}

#[derive(Default)]
struct MemoryKeyStore {
    key: Mutex<Option<Vec<u8>>>,
}

impl MemoryKeyStore {
    fn status(&self, root: &Path, repository: &Path) -> VaultStatus {
        VaultStatus::from((root, repository, |vault_id: &str| self.load(vault_id)))
    }

    fn load(&self, _vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        self.key
            .lock()
            .unwrap()
            .clone()
            .map(Zeroizing::new)
            .ok_or_else(|| "key unavailable".to_string())
    }
}

#[test]
fn missing_vault_key_distinguishes_registered_recovery_methods() {
    let repository = TempDir::new("vmux-vault-storage").unwrap();
    let keys = MemoryKeyStore::default();

    assert_eq!(
        Zeroizing::<Vec<u8>>::try_from(RepositoryKey {
            repository: repository.path(),
            vault_id: "vault",
            load_key: |vault_id: &str| keys.load(vault_id),
        })
        .unwrap_err(),
        "This Vault is locked on this device. No recovery method is registered. Open it on a device that can already unlock it, then add a Recovery Key."
    );

    let envelope = RecoveryEnvelope {
        version: FORMAT_VERSION,
        wrapped_key: vec![1, 2, 3],
    };
    let directory = repository.path().join(RECOVERY_DIR);
    fs::create_dir_all(&directory).unwrap();
    fs::write(
        directory.join(RECOVERY_FILE),
        ron::to_string(&envelope).unwrap(),
    )
    .unwrap();

    assert_eq!(
        Zeroizing::<Vec<u8>>::try_from(RepositoryKey {
            repository: repository.path(),
            vault_id: "vault",
            load_key: |vault_id: &str| keys.load(vault_id),
        })
        .unwrap_err(),
        "key unavailable",
        "with a recovery method on record the real error surfaces, not the no-method advice"
    );
}

#[test]
fn vault_status_requires_an_accessible_encryption_key() {
    let root = TempDir::new("vmux-vault-storage").unwrap();
    let repository = FixedKeyStore::prepare_repository(root.path());
    let keys = FixedKeyStore::new(47);
    let files = BTreeMap::<String, LocalEntry>::try_from(VaultSync(root.path())).unwrap();
    VaultRepositoryPath::try_from((
        &VaultRepositoryPath::from(repository.as_path()),
        "vault-47",
        keys.key.as_slice(),
        &files,
        None,
    ))
    .unwrap();
    FixedKeyStore::commit_all(&repository, "Initialize vmux Vault").unwrap();
    <()>::try_from(VaultLocalStateFile(&repository, &files)).unwrap();

    assert!(keys.status(root.path(), &repository).unlocked);
    assert!(
        !MemoryKeyStore::default()
            .status(root.path(), &repository)
            .unlocked
    );
}

#[test]
fn invalid_saved_github_account_uses_reauthentication_flow() {
    let source = r#"{
            "hosts": {
                "github.com": [{
                    "state": "error",
                    "active": true,
                    "host": "github.com",
                    "login": "octocat"
                }]
            }
        }"#;

    assert!(SavedGitHubAccount::try_from(source).unwrap().0);
    assert!(!SavedGitHubAccount::try_from(r#"{"hosts":{}}"#).unwrap().0);
}

#[test]
fn github_owner_picker_only_includes_organizations_that_can_create_repositories() {
    let source = r#"{
            "data": {
                "viewer": {
                    "login": "octocat",
                    "organizations": {
                        "nodes": [
                            {"login": "stale-org", "viewerCanCreateRepositories": false},
                            {"login": "writable-org", "viewerCanCreateRepositories": true}
                        ]
                    }
                }
            }
        }"#;

    assert_eq!(
        GraphQlOwners::try_from(source).unwrap(),
        GraphQlOwners {
            owner: "octocat".to_string(),
            owners: vec!["octocat".to_string(), "writable-org".to_string()],
        }
    );
}

#[test]
fn github_device_code_is_extracted_from_cli_progress() {
    assert_eq!(
        GitHubDeviceCode::try_from("! First, copy your one-time code: ABCD-1234").ok(),
        Some(GitHubDeviceCode("ABCD-1234".to_string()))
    );
    assert_eq!(
        GitHubDeviceCode::try_from("One-time code (WXYZ-9876) copied to clipboard").ok(),
        Some(GitHubDeviceCode("WXYZ-9876".to_string()))
    );
    assert_eq!(
        GitHubDeviceCode::try_from("authentication pending").ok(),
        None
    );
}

#[test]
fn github_auth_streams_the_device_code() {
    let mut command = Command::new("sh");
    command.args([
        "-c",
        "printf 'One-time code (ABCD-1234) copied to clipboard\\n' >&2",
    ]);
    let mut codes = Vec::new();

    <()>::try_from(GitHubAuthProcess {
        command,
        progress: &mut |code| codes.push(code),
        canceled: &|| false,
    })
    .unwrap();

    assert_eq!(codes, vec!["ABCD-1234"]);
}

#[test]
fn github_auth_can_be_canceled() {
    let mut command = Command::new("sh");
    command.args([
        "-c",
        "printf 'One-time code (ABCD-1234) copied to clipboard\\n' >&2; exec sleep 10",
    ]);
    let canceled = Arc::new(AtomicBool::new(false));
    let cancel = canceled.clone();
    let canceler = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        cancel.store(true, Ordering::Relaxed);
    });

    let result = <()>::try_from(GitHubAuthProcess {
        command,
        progress: &mut |_| {},
        canceled: &|| canceled.load(Ordering::Relaxed),
    });
    canceler.join().unwrap();

    assert_eq!(result, Err("GitHub authorization canceled".to_string()));
}

#[test]
fn github_auth_does_not_deadlock_when_io_task_pool_is_saturated() {
    let pool = bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
    let workers = pool.thread_num().max(1);
    let barrier = Arc::new(Barrier::new(workers + 1));
    let release = Arc::new(Barrier::new(workers + 1));
    let mut blockers = Vec::with_capacity(workers);
    for _ in 0..workers {
        let barrier = barrier.clone();
        let release = release.clone();
        blockers.push(pool.spawn(async move {
            barrier.wait();
            release.wait();
        }));
    }
    barrier.wait();

    let mut command = Command::new("sh");
    command.args([
        "-c",
        "i=0; while [ $i -lt 2000 ]; do printf 'padding-line-0123456789abcdef0123456789abcdef0123456789abcdef\\n'; i=$((i + 1)); done; printf 'One-time code (ABCD-1234) copied to clipboard\\n' >&2",
    ]);
    let mut codes = Vec::new();
    let result = <()>::try_from(GitHubAuthProcess {
        command,
        progress: &mut |code| codes.push(code),
        canceled: &|| false,
    });

    release.wait();
    for blocker in blockers {
        block_on(blocker);
    }

    assert_eq!(result, Ok(()));
    assert_eq!(codes, vec!["ABCD-1234"]);
}

#[test]
fn encrypted_data_rejects_wrong_keys_and_tampering() {
    let key = vec![7; KEY_LEN];
    let wrong_key = vec![8; KEY_LEN];
    let encrypted = Vec::try_from(VaultCrypto {
        key: &key,
        aad: b"path",
        payload: b"secret",
    })
    .unwrap();

    assert_eq!(
        Zeroizing::<Vec<u8>>::try_from(VaultCrypto {
            key: &key,
            aad: b"path",
            payload: &encrypted,
        })
        .unwrap()
        .as_slice(),
        b"secret"
    );
    assert!(
        Zeroizing::<Vec<u8>>::try_from(VaultCrypto {
            key: &wrong_key,
            aad: b"path",
            payload: &encrypted,
        })
        .is_err()
    );
    let mut tampered = encrypted;
    *tampered.last_mut().unwrap() ^= 1;
    assert!(
        Zeroizing::<Vec<u8>>::try_from(VaultCrypto {
            key: &key,
            aad: b"path",
            payload: &tampered,
        })
        .is_err()
    );
}

#[test]
fn recovery_key_format_round_trips_and_rejects_invalid_input() {
    let key = [0xab; KEY_LEN];
    let encoded = Zeroizing::<String>::from(&GeneratedRecoveryKey::from(key));

    assert!(encoded.starts_with("vmux-abab-"));
    assert_eq!(
        GeneratedRecoveryKey::try_from(encoded.as_str())
            .unwrap()
            .0
            .as_slice(),
        &key
    );
    assert!(GeneratedRecoveryKey::try_from("vmux-not-a-key").is_err());
}

#[test]
fn recovery_key_creation_survives_remote_upload_failure() {
    let root = TempDir::new("vmux-vault-storage").unwrap();
    let repository = FixedKeyStore::prepare_repository(root.path());
    let keys = FixedKeyStore::new(44);
    let files = BTreeMap::<String, LocalEntry>::try_from(VaultSync(root.path())).unwrap();
    VaultRepositoryPath::try_from((
        &VaultRepositoryPath::from(repository.as_path()),
        "vault-44",
        keys.key.as_slice(),
        &files,
        None,
    ))
    .unwrap();
    FixedKeyStore::commit_all(&repository, "Initialize vmux Vault").unwrap();
    let unavailable = root.path().join("missing-remote.git");
    FixedKeyStore::run_git(
        &repository,
        &["remote", "add", "origin", unavailable.to_str().unwrap()],
    )
    .unwrap();

    let recovery_key_bytes = [46; KEY_LEN];
    let recovery_key = Zeroizing::<String>::from(&GeneratedRecoveryKey::from(recovery_key_bytes));
    let vault_recovery = VaultRecovery {
        repository: repository.clone(),
    };
    let recovery = RecoveryKeyCreation::try_from((
        &vault_recovery,
        |vault_id: &str| keys.load(vault_id),
        recovery_key_bytes.as_slice(),
    ))
    .unwrap();

    assert!(recovery.pending_upload);
    assert_eq!(
        GeneratedRecoveryKey::try_from(recovery_key.as_str())
            .unwrap()
            .0
            .len(),
        KEY_LEN
    );
    assert!(
        Option::<RecoveryEnvelope>::try_from(&VaultRepositoryPath::from(repository.as_path()))
            .unwrap()
            .is_some()
    );
}

#[test]
fn managed_path_filter_includes_authored_vault_content_only() {
    let storage = VaultStorage::default();
    let root = storage.root.as_path();
    let manages = |path: &Path| {
        path.strip_prefix(root).ok().is_some_and(|relative| {
            !relative.as_os_str().is_empty()
                && !bool::from(ManagedPath {
                    path: relative,
                    include_suffixes: true,
                })
        })
    };

    assert!(manages(&root.join("settings.ron")));
    assert!(manages(&root.join("tools.ron")));
    assert!(manages(&root.join("mcp.ron")));
    assert!(manages(&root.join("cli/tui.ron")));
    assert!(manages(&root.join("knowledge/note.md")));
    assert!(manages(&root.join("tools/Brewfile")));
    assert!(!manages(&root.join("mcp.local.ron")));
    assert!(!manages(&root.join("tools/tools.toml.migrated")));
    assert!(!manages(&root.join(".tools.ron.lock")));
    assert!(!manages(&root.join("settings.ron.tmp")));
    assert!(!manages(&root.join("workspace/repo/file.rs")));
    assert!(!manages(&root.join("profiles/personal/store.ron")));
    assert!(!manages(&root.join("knowledge/.DS_Store")));
    assert!(!manages(&root.join("knowledge/.git/config")));
    assert!(!manages(
        &root.join("knowledge/.git/hooks/pre-commit.sample")
    ));
    assert!(!manages(&root.join("nested/.vmux-vault/state.ron")));

    for entry in vmux_profile::STORAGE_CATALOG {
        if entry.scope != vmux_profile::StorageScope::Config {
            continue;
        }
        let expected = entry.vault_sync == vmux_profile::VaultSyncPolicy::Synced;
        assert_eq!(
            manages(&root.join(entry.relative_path)),
            expected,
            "vault sync mismatch for catalog entry {} ({})",
            entry.id,
            entry.relative_path
        );
    }
}
