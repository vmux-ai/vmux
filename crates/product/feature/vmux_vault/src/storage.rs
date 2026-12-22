pub use connect::RepositoryVisibility;
#[cfg(feature = "host")]
pub(crate) use files::FileAttributes;
pub(crate) use files::VaultFileIo;
pub use keys::{VaultCredentialTarget, VaultKeyBlob};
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
        let profile = vmux_profile::ProfilePaths::current();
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
}
