use std::fs;
use std::path::PathBuf;

use ring::rand::{SecureRandom, SystemRandom};
use vmux_path::UserHome;
use vmux_profile::safe_storage::{
    ProtectedFile, ProtectedFileBytes, ProtectedFileSaved, SafeStorageCipher, SafeStorageContext,
    SafeStorageName, SilentRootKey, UnwrappedVaultKey, WrappedVaultKey,
};
use zeroize::Zeroizing;

use super::{
    CloudStorageQuery, CreatedVaultKeyContext, GeneratedVaultKey, VaultEnvConfig, VaultKeyContext,
    VaultKeyObserved, VaultKeyRead, VaultKeyWritten,
};
use crate::storage::keys::{KeyWriteReceipt, LOCKED};

impl From<()> for VaultEnvConfig {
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
    fn from(application_data: PathBuf) -> Self {
        Self(SafeStorageContext::from(application_data))
    }
}

impl TryFrom<(&VaultKeyContext, &str)> for VaultKeyRead {
    type Error = String;

    fn try_from((context, vault_id): (&VaultKeyContext, &str)) -> Result<Self, String> {
        let file = ProtectedFile::from((
            context,
            PathBuf::from("vault").join(format!("{}.bin", SafeStorageName::from(vault_id).0)),
        ));
        let envelope = ProtectedFileBytes::try_from(&file)
            .map_err(|error| error.to_string())?
            .0
            .ok_or_else(|| LOCKED.to_string())?;
        UnwrappedVaultKey::try_from((context, vault_id, envelope.as_slice()))
            .map(|unwrapped| Self(unwrapped.0))
            .map_err(|error| error.to_string())
    }
}

impl TryFrom<(&VaultKeyContext, &str)> for VaultKeyObserved {
    type Error = String;

    fn try_from((context, vault_id): (&VaultKeyContext, &str)) -> Result<Self, String> {
        let file = ProtectedFile::from((
            context,
            PathBuf::from("vault").join(format!("{}.bin", SafeStorageName::from(vault_id).0)),
        ));
        let Some(envelope) = ProtectedFileBytes::try_from(&file)
            .map_err(|error| error.to_string())?
            .0
        else {
            return Ok(Self(None));
        };
        let Some(root) = SilentRootKey::try_from(context)
            .map_err(|error| error.to_string())?
            .0
        else {
            return Ok(Self(None));
        };
        let cipher = SafeStorageCipher::from(root);
        UnwrappedVaultKey::try_from((&cipher, vault_id, envelope.as_slice()))
            .map(|unwrapped| Self(Some(unwrapped.0)))
            .map_err(|error| error.to_string())
    }
}

impl TryFrom<usize> for GeneratedVaultKey {
    type Error = String;

    fn try_from(len: usize) -> Result<Self, String> {
        let mut key = Zeroizing::new(vec![0_u8; len]);
        SystemRandom::new()
            .fill(&mut key)
            .map_err(|_| "failed to generate Vault encryption key".to_string())?;
        Ok(Self(key))
    }
}

impl TryFrom<(&VaultKeyContext, &str, &[u8])> for VaultKeyWritten {
    type Error = String;

    fn try_from((context, vault_id, key): (&VaultKeyContext, &str, &[u8])) -> Result<Self, String> {
        let file = ProtectedFile::from((
            context,
            PathBuf::from("vault").join(format!("{}.bin", SafeStorageName::from(vault_id).0)),
        ));
        let created = ProtectedFileBytes::try_from(&file)
            .map_err(|error| error.to_string())?
            .0
            .is_none();
        let envelope = WrappedVaultKey::try_from((context, vault_id, key))
            .map_err(|error| error.to_string())?
            .0;
        ProtectedFileSaved::try_from((&file, envelope.as_slice()))
            .map_err(|error| error.to_string())?;
        Ok(Self(KeyWriteReceipt { created }))
    }
}
