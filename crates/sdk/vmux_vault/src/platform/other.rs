use std::fs;
#[cfg(not(unix))]
use std::fs::Metadata;
#[cfg(not(unix))]
use std::path::Path;
use std::path::PathBuf;

#[cfg(not(unix))]
use vmux_path::EnvText;
use vmux_path::UserHome;

use super::{
    CloudStorageQuery, CreatedVaultKeyContext, EnvConfig, GeneratedVaultKey, VaultKeyContext,
    VaultKeyObserved, VaultKeyRead, VaultKeyWritten,
};
#[cfg(not(unix))]
use super::{CreatedSymlink, FileMode, HostDeviceName, SymlinkTarget};
use crate::storage::keys::LOCKED;

#[cfg(not(unix))]
impl From<&Metadata> for FileMode {
    fn from(_metadata: &Metadata) -> Self {
        Self(0)
    }
}

#[cfg(not(unix))]
impl TryFrom<&Path> for SymlinkTarget {
    type Error = String;

    fn try_from(_path: &Path) -> Result<Self, String> {
        Err("Vault symlinks are not supported on this platform".to_string())
    }
}

#[cfg(not(unix))]
impl TryFrom<(&Path, &[u8])> for CreatedSymlink {
    type Error = String;

    fn try_from((_path, _target): (&Path, &[u8])) -> Result<Self, String> {
        Err("Vault symlinks are not supported on this platform".to_string())
    }
}

#[cfg(not(unix))]
impl From<()> for HostDeviceName {
    fn from((): ()) -> Self {
        Self(["COMPUTERNAME", "HOSTNAME"].into_iter().find_map(|key| {
            EnvText::from(key)
                .0
                .map(|device| device.trim().to_string())
                .filter(|device| !device.is_empty())
        }))
    }
}

impl From<()> for EnvConfig {
    fn from((): ()) -> Self {
        Self {
            home_dir: UserHome::current().map(PathBuf::from),
            ..Self::default()
        }
    }
}

impl From<CloudStorageQuery<'_>> for Vec<PathBuf> {
    fn from(CloudStorageQuery(provider, env): CloudStorageQuery<'_>) -> Self {
        let Some(home) = env.home_dir.as_deref() else {
            return Vec::new();
        };
        let prefixes: &[&str] = match provider {
            "Google Drive" => &["GoogleDrive"],
            "Dropbox" => &["Dropbox"],
            "OneDrive" => &["OneDrive"],
            _ => return Vec::new(),
        };
        let mut roots = fs::read_dir(home.join("Library/CloudStorage"))
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                prefixes.iter().any(|prefix| name.starts_with(prefix))
            })
            .map(|entry| {
                let root = entry.path();
                if provider == "Google Drive" && root.join("My Drive").is_dir() {
                    root.join("My Drive")
                } else {
                    root
                }
            })
            .collect::<Vec<_>>();
        for fallback in prefixes.iter().map(|prefix| home.join(prefix)) {
            if fallback.is_dir() {
                roots.push(fallback);
            }
        }
        roots.sort();
        roots.dedup();
        roots
    }
}

impl From<PathBuf> for CreatedVaultKeyContext {
    fn from(_application_data: PathBuf) -> Self {
        Self(())
    }
}

impl TryFrom<(&VaultKeyContext, &str)> for VaultKeyRead {
    type Error = String;

    fn try_from((_context, _vault_id): (&VaultKeyContext, &str)) -> Result<Self, String> {
        Err(LOCKED.to_string())
    }
}

impl TryFrom<(&VaultKeyContext, &str)> for VaultKeyObserved {
    type Error = String;

    fn try_from((_context, _vault_id): (&VaultKeyContext, &str)) -> Result<Self, String> {
        Ok(Self(None))
    }
}

impl TryFrom<usize> for GeneratedVaultKey {
    type Error = String;

    fn try_from(_len: usize) -> Result<Self, String> {
        Err("Encrypted Vault key storage is not available on this platform".to_string())
    }
}

impl TryFrom<(&VaultKeyContext, &str, &[u8])> for VaultKeyWritten {
    type Error = String;

    fn try_from(
        (_context, _vault_id, _key): (&VaultKeyContext, &str, &[u8]),
    ) -> Result<Self, String> {
        Err("Encrypted Vault key storage is not available on this platform".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_without_fixture_returns_unavailable_error() {
        let Err(error) = VaultKeyWritten::try_from((&(), "vault-id", &[7u8; 32][..])) else {
            panic!("write must fail on unsupported platforms");
        };
        assert_eq!(
            error,
            "Encrypted Vault key storage is not available on this platform"
        );
    }
}
