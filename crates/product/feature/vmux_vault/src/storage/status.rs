use std::path::{Path, PathBuf};

use super::VaultStorage;
#[cfg(feature = "host")]
use super::connect::GitHubAuthorization;
use super::connect::VaultRepository;
use super::keys::KeyStore;
use super::recovery::RecoveryEnvelope;
use super::repository::VaultRepositoryPath;
use super::sync::VaultLocalState;

use vmux_api::vault::VaultProvider;
use vmux_api::vault::VaultStatusSnapshot;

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

struct LockedKeyStore;

impl KeyStore for LockedKeyStore {
    fn load(&self, _vault_id: &str) -> Result<zeroize::Zeroizing<Vec<u8>>, String> {
        Err(super::keys::LOCKED.into())
    }
}

impl VaultStatus {
    pub fn inspect(storage: &VaultStorage) -> Self {
        Self::at(storage.root(), storage.repository(), &LockedKeyStore)
    }

    #[cfg(feature = "host")]
    pub(crate) fn current(
        storage: &VaultStorage,
        keys: &super::keys::port::KeyObservation<'_>,
    ) -> Self {
        Self::at(storage.root(), storage.repository(), keys)
    }

    #[cfg(feature = "host")]
    pub(crate) fn current_with_repositories(
        storage: &VaultStorage,
        keys: &super::keys::port::KeyObservation<'_>,
    ) -> Self {
        let mut status = Self::current(storage, keys);
        if !status.initialized || status.remote.is_empty() {
            match GitHubAuthorization::identity_and_repositories() {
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

    pub(super) fn at<K: KeyStore>(root: &Path, repository: &Path, keys: &K) -> Self {
        let vault = VaultRepositoryPath::at(repository);
        let git = vault.git();
        let initialized = repository.join(".git").is_dir();
        let manifest = initialized
            .then(|| vault.manifest())
            .transpose()
            .ok()
            .flatten();
        let unlocked = manifest.as_ref().is_some_and(|manifest| {
            vault.state_path().is_file() && keys.load(&manifest.vault_id).is_ok()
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
            match RecoveryEnvelope::read(repository) {
                Ok(envelope) => status.recovery_enabled = envelope.is_some(),
                Err(error) => status.error = error,
            }
        }
        if initialized {
            status.remote = git.optional(&["remote", "get-url", "origin"]);
            status.branch = git.optional(&["branch", "--show-current"]);
            if let Ok((tracked, dirty, pending_paths)) =
                VaultLocalState::inventory(root, repository)
            {
                status.tracked_count = tracked;
                status.dirty = dirty;
                status.pending_paths = pending_paths;
            }
            if !status.remote.is_empty() {
                let counts =
                    git.optional(&["rev-list", "--left-right", "--count", "HEAD...@{upstream}"]);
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

    pub fn snapshot(&self) -> VaultStatusSnapshot {
        let remote = self.sanitized_remote();
        let connected = self.initialized && remote.is_some();
        let provider = if !connected {
            None
        } else {
            remote.as_deref().map(Self::provider)
        };
        VaultStatusSnapshot {
            root: self.root.to_string_lossy().into_owned(),
            connected,
            encrypted: self.encrypted,
            unlocked: self.unlocked,
            recovery_key: self.recovery_enabled,
            automatic_backup: true,
            provider,
            remote,
            branch: self.branch.clone(),
            local_changes: self.dirty,
            ahead: self.ahead,
            behind: self.behind,
            sync_needed: self.dirty > 0 || self.ahead > 0 || self.behind > 0,
        }
    }

    pub(crate) fn sanitize_remote_url(raw: &str) -> Option<String> {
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

    pub(crate) fn sanitized_remote(&self) -> Option<String> {
        Self::sanitize_remote_url(&self.remote)
    }

    fn provider(remote: &str) -> VaultProvider {
        if Path::new(remote).is_absolute() {
            return VaultProvider::CloudFolder;
        }
        if Self::is_github_remote(remote) {
            return VaultProvider::Github;
        }
        VaultProvider::Git
    }

    fn is_github_remote(remote: &str) -> bool {
        if let Ok(remote) = url::Url::parse(remote) {
            return remote
                .host_str()
                .is_some_and(|host| host.eq_ignore_ascii_case("github.com"));
        }
        if remote.contains("://") {
            return false;
        }
        let Some((authority, path)) = remote.split_once(':') else {
            return false;
        };
        if authority.is_empty()
            || path.is_empty()
            || authority.contains('/')
            || authority.contains('\\')
        {
            return false;
        }
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        host.eq_ignore_ascii_case("github.com")
    }
}
