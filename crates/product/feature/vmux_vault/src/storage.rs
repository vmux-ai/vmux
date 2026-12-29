pub use connect::RepositoryVisibility;
pub(crate) use files::VaultFile;
#[cfg(feature = "host")]
pub(crate) use files::{VaultFingerprintVerifier, VaultRoot};
pub use keys::{VaultCredentialTarget, VaultKeyBlob};
#[cfg(feature = "host")]
pub(crate) use process::{BareFolderInit, VaultGhExec, VaultGitExec, VaultTextMerge};
pub use recovery::{GeneratedRecoveryKey, VaultRecovery};
#[cfg(feature = "host")]
pub(crate) use recovery::{RECOVERY_DIR, RECOVERY_FILE, RecoveryEnvelope};
#[cfg(feature = "host")]
pub(crate) use repository::VaultRepositoryPath;
#[cfg(feature = "host")]
pub(crate) use snapshot::{
    EntryKind, FileTimestamp, Hex, INDEX_FILE, LocalEntry, LocalFingerprint, MANIFEST_FILE,
    OBJECTS_DIR, RemoteManifest, SnapshotPath,
};
pub use status::VaultStatus;
use std::path::{Path, PathBuf};
#[cfg(feature = "host")]
pub(crate) use sync::{LocalPath, RonMap, VaultLocalState, VaultLocalStateFile, VaultSync};

mod connect;
mod files;
#[cfg(feature = "host")]
pub(crate) mod key_port;
pub(crate) mod keys;
#[cfg(feature = "host")]
mod process;
mod recovery;
mod repository;
mod snapshot;
mod status;
mod sync;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultStorage {
    pub(crate) root: PathBuf,
    pub(crate) repository: PathBuf,
}

impl VaultStorage {
    pub fn at(root: impl Into<PathBuf>, repository: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            repository: repository.into(),
        }
    }

    pub fn current() -> Self {
        let profile = vmux_profile::Paths::current();
        Self {
            root: profile.config(),
            repository: profile.application_data().join("vault"),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn repository(&self) -> &Path {
        &self.repository
    }

    pub fn manages(&self, path: &Path) -> bool {
        path.strip_prefix(&self.root).ok().is_some_and(|relative| {
            !relative.as_os_str().is_empty() && !sync::ManagedPath(relative).ignored()
        })
    }

    pub fn connect_github_with_progress<F, C>(
        &self,
        progress: F,
        canceled: C,
    ) -> Result<String, String>
    where
        F: FnMut(String),
        C: Fn() -> bool,
    {
        String::try_from(connect::GitHubConnect {
            host: "github.com",
            progress,
            canceled,
        })
    }
}
