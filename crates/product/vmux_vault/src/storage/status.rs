use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[cfg(feature = "host")]
use bevy_tasks::block_on;
#[cfg(feature = "host")]
use vmux_ecs::channel::ChannelSender;
use zeroize::Zeroizing;

use super::VaultStorage;
#[cfg(feature = "host")]
use super::connect::GitHubAccountQuery;
use super::connect::VaultRepository;
#[cfg(feature = "host")]
use super::key_port::{KeyObservation, ObserveKeyRequest};
use super::recovery::RecoveryEnvelope;
use super::repository::{GitRepository, VaultRepositoryPath};
use super::snapshot::{LocalFingerprint, LocalStateEntry, RemoteManifest};
use super::sync::{VaultLocalState, VaultSync};

use crate::state::{VaultProvider, VaultStatusSnapshot};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VaultStatus {
    pub root: PathBuf,
    pub initialized: bool,
    pub encrypted: bool,
    pub unlocked: bool,
    pub vault_id: String,
    pub cipher: String,
    pub recovery_enabled: bool,
    pub remote: String,
    pub branch: String,
    pub tracked_count: u32,
    pub dirty: u32,
    pub pending_paths: Vec<String>,
    pub ahead: u32,
    pub behind: u32,
    pub github_owner: String,
    pub github_owners: Vec<String>,
    pub repositories: Vec<VaultRepository>,
    pub error: String,
}

impl From<&VaultStorage> for VaultStatus {
    fn from(storage: &VaultStorage) -> Self {
        Self::from((
            storage.root.as_path(),
            storage.repository.as_path(),
            |_: &str| Err(super::keys::LOCKED.into()),
        ))
    }
}

impl<F: Fn(&str) -> Result<Zeroizing<Vec<u8>>, String>> From<(&Path, &Path, F)> for VaultStatus {
    fn from((root, repository, load_key): (&Path, &Path, F)) -> Self {
        let vault = VaultRepositoryPath::from(repository);
        let initialized = repository.join(".git").is_dir();
        let manifest = initialized
            .then(|| RemoteManifest::try_from(&vault))
            .transpose()
            .ok()
            .flatten();
        let unlocked = manifest.as_ref().is_some_and(|manifest| {
            PathBuf::from(&vault).is_file() && load_key(&manifest.vault_id).is_ok()
        });
        let mut status = Self {
            root: root.to_path_buf(),
            initialized,
            encrypted: manifest.is_some(),
            unlocked,
            ..Self::default()
        };
        if let Some(manifest) = manifest {
            status.vault_id = manifest.vault_id.clone();
            status.cipher = manifest.cipher.clone();
            match Option::<RecoveryEnvelope>::try_from(&vault) {
                Ok(envelope) => status.recovery_enabled = envelope.is_some(),
                Err(error) => status.error = error,
            }
        }
        if initialized {
            status.remote = String::try_from(GitRepository {
                root: repository.to_path_buf(),
                args: vec!["remote".into(), "get-url".into(), "origin".into()],
            })
            .unwrap_or_default();
            status.branch = String::try_from(GitRepository {
                root: repository.to_path_buf(),
                args: vec!["branch".into(), "--show-current".into()],
            })
            .unwrap_or_default();
            if let Ok(local) = BTreeMap::<String, LocalFingerprint>::try_from(VaultSync(root)) {
                let state =
                    BTreeMap::<String, LocalStateEntry>::try_from(VaultLocalState(repository))
                        .unwrap_or_default();
                status.tracked_count = local.len() as u32;
                let paths = local
                    .keys()
                    .chain(state.keys())
                    .cloned()
                    .collect::<BTreeSet<_>>();
                let changed: Vec<String> = paths
                    .into_iter()
                    .filter(|path| match (local.get(path), state.get(path)) {
                        (Some(local), Some(state)) => {
                            local.kind != state.kind
                                || local.mode != state.mode
                                || local.size != state.size
                                || local.modified_secs != state.modified_secs
                                || local.modified_nanos != state.modified_nanos
                        }
                        (None, None) => false,
                        _ => true,
                    })
                    .collect();
                status.dirty = changed.len() as u32;
                status.pending_paths = if !changed.is_empty() {
                    changed.into_iter().take(12).collect()
                } else {
                    local.keys().take(12).cloned().collect()
                };
            }
            if !status.remote.is_empty() {
                let counts = String::try_from(GitRepository {
                    root: repository.to_path_buf(),
                    args: vec![
                        "rev-list".into(),
                        "--left-right".into(),
                        "--count".into(),
                        "HEAD...@{upstream}".into(),
                    ],
                })
                .unwrap_or_default();
                let mut values = counts.split_whitespace();
                status.ahead = values
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
                status.behind = values
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
            }
        } else if root.join(".git").is_dir() {
            status.error = "A legacy plaintext Vault was found. Create a new encrypted repository; reusing its remote would leave plaintext in Git history.".to_string();
        }
        status
    }
}

#[cfg(feature = "host")]
impl From<(&VaultStorage, &KeyObservation<'_>, bool)> for VaultStatus {
    fn from(
        (storage, keys, load_repositories): (&VaultStorage, &KeyObservation<'_>, bool),
    ) -> Self {
        let mut status = Self::from((
            storage.root.as_path(),
            storage.repository.as_path(),
            |vault_id: &str| {
                let (reply, response) = ChannelSender::bounded(1);
                keys.0
                    .observe
                    .send(ObserveKeyRequest {
                        origin: keys.0.origin,
                        vault_id: vault_id.to_string(),
                        reply,
                    })
                    .map_err(|_| "Vault key operation retired".to_string())?;
                block_on(response.recv())
                    .ok_or_else(|| "Vault key operation retired".to_string())?
            },
        ));
        if load_repositories && (!status.initialized || status.remote.is_empty()) {
            match <(String, Vec<String>, Vec<VaultRepository>)>::try_from(
                &GitHubAccountQuery::default(),
            ) {
                Ok((owner, owners, repositories)) => {
                    status.github_owner = owner;
                    status.github_owners = owners;
                    status.repositories = repositories;
                }
                Err(error) => status.error = error,
            }
        }
        status
    }
}

impl From<&VaultStatus> for VaultStatusSnapshot {
    fn from(status: &VaultStatus) -> Self {
        let remote = Option::<String>::from(status);
        let connected = status.initialized && remote.is_some();
        let provider = if !connected {
            None
        } else {
            remote
                .as_deref()
                .map(|raw| VaultProvider::from(RemoteUrl(raw)))
        };
        Self {
            root: status.root.to_string_lossy().into_owned(),
            connected,
            encrypted: status.encrypted,
            unlocked: status.unlocked,
            recovery_key: status.recovery_enabled,
            automatic_backup: true,
            provider,
            remote,
            branch: status.branch.clone(),
            local_changes: status.dirty,
            ahead: status.ahead,
            behind: status.behind,
            sync_needed: status.dirty > 0 || status.ahead > 0 || status.behind > 0,
        }
    }
}

impl From<&VaultStatus> for Option<String> {
    fn from(status: &VaultStatus) -> Self {
        let raw = status.remote.as_str();
        if raw.is_empty() {
            return None;
        }
        let Ok(mut remote) = url::Url::parse(raw) else {
            if raw.contains("://") {
                return None;
            }
            return Some(raw.to_string());
        };
        if remote.username().is_empty() && remote.password().is_none() {
            return Some(raw.to_string());
        }
        if remote.set_username("").is_err() || remote.set_password(None).is_err() {
            return None;
        }
        Some(remote.to_string())
    }
}

struct RemoteUrl<'a>(&'a str);

impl From<RemoteUrl<'_>> for VaultProvider {
    fn from(remote: RemoteUrl<'_>) -> Self {
        let remote = remote.0;
        if Path::new(remote).is_absolute() {
            return Self::CloudFolder;
        }
        if let Ok(parsed) = url::Url::parse(remote) {
            if parsed
                .host_str()
                .is_some_and(|host| host.eq_ignore_ascii_case("github.com"))
            {
                return Self::Github;
            }
            return Self::Git;
        }
        if !remote.contains("://")
            && let Some((authority, path)) = remote.split_once(':')
            && !authority.is_empty()
            && !path.is_empty()
            && !authority.contains('/')
            && !authority.contains('\\')
            && authority
                .rsplit_once('@')
                .map_or(authority, |(_, host)| host)
                .eq_ignore_ascii_case("github.com")
        {
            return Self::Github;
        }
        Self::Git
    }
}
