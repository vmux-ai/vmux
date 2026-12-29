use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::str;

use ring::hkdf;
use ring::rand::{SecureRandom, SystemRandom};
use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::VaultStorage;
#[cfg(feature = "host")]
use super::keys::port::KeyPortIo;
use super::repository::VaultRepositoryPath;
use super::snapshot::{Hex, HexBytes, KEY_LEN, LocalEntry, RemoteManifest, VaultCrypto};
#[cfg(feature = "host")]
use crate::host::key::KeyPort;

pub(crate) const RECOVERY_DIR: &str = "keys/recovery";
pub(crate) const RECOVERY_FILE: &str = "default.ron";

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct RecoveryEnvelope {
    pub(super) version: u32,
    pub(super) wrapped_key: Vec<u8>,
}

struct RecoveryKeyLength;

#[derive(Debug)]
pub struct RecoveryKeyCreation {
    pub pending_upload: bool,
}

pub struct GeneratedRecoveryKey(Zeroizing<[u8; KEY_LEN]>);

#[derive(Clone)]
pub struct VaultRecovery {
    repository: PathBuf,
}

impl hkdf::KeyType for RecoveryKeyLength {
    fn len(&self) -> usize {
        KEY_LEN
    }
}

impl GeneratedRecoveryKey {
    pub fn generate() -> Result<Self, String> {
        let mut bytes = Zeroizing::new([0_u8; KEY_LEN]);
        SystemRandom::new()
            .fill(bytes.as_mut())
            .map_err(|_| "failed to generate secure random data".to_string())?;
        Ok(Self(bytes))
    }

    pub fn display(&self) -> Zeroizing<String> {
        Zeroizing::new(Self::format(self.0.as_ref()))
    }

    fn as_bytes(&self) -> &[u8] {
        self.0.as_ref()
    }

    pub(super) fn format(key: &[u8]) -> String {
        let encoded = String::from(Hex::from(key));
        let groups = encoded
            .as_bytes()
            .chunks(4)
            .map(|group| str::from_utf8(group).unwrap_or_default())
            .collect::<Vec<_>>();
        format!("vmux-{}", groups.join("-"))
    }

    pub(super) fn parse(source: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let compact = source
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|character| !character.is_ascii_whitespace() && *character != '-')
            .collect::<String>();
        let encoded = compact.strip_prefix("vmux").unwrap_or(&compact);
        if encoded.len() != KEY_LEN * 2 {
            return Err("Invalid Vault Recovery Key".to_string());
        }
        let key = HexBytes::try_from(encoded)
            .map(Vec::from)
            .map_err(|_| "Invalid Vault Recovery Key".to_string())?;
        VaultCrypto::new(&key).map_err(|_| "Invalid Vault Recovery Key".to_string())?;
        Ok(Zeroizing::new(key))
    }
}

impl VaultRecovery {
    const MANIFEST_VERSION: u32 = 3;

    pub fn current() -> Self {
        let storage = VaultStorage::current();
        Self::from_storage(&storage)
    }

    pub(crate) fn from_storage(storage: &VaultStorage) -> Self {
        Self {
            repository: storage.repository.clone(),
        }
    }

    #[cfg(feature = "host")]
    pub(crate) fn create(
        &self,
        recovery_key: GeneratedRecoveryKey,
        keys: &KeyPort,
    ) -> Result<RecoveryKeyCreation, String> {
        self.create_with(
            |vault_id| KeyPortIo(keys).load(vault_id),
            recovery_key.as_bytes(),
        )
    }

    pub(crate) fn decrypt_for_unlock(
        &self,
        recovery_key: &str,
    ) -> Result<
        (
            RemoteManifest,
            Zeroizing<Vec<u8>>,
            BTreeMap<String, LocalEntry>,
        ),
        String,
    > {
        let recovery_key = GeneratedRecoveryKey::parse(recovery_key)?;
        let vault = VaultRepositoryPath::at(&self.repository);
        let manifest = vault.manifest()?;
        let envelope = RecoveryEnvelope::read(&self.repository)?
            .ok_or_else(|| "This Vault has no Recovery Key".to_string())?;
        let key = envelope.open(&manifest.vault_id, &recovery_key)?;
        let (_, remote_files) = vault.load_encrypted_snapshot(&key)?;
        Ok((manifest, key, remote_files))
    }

    #[cfg(test)]
    pub(super) fn at(_root: &Path, repository: &Path) -> Self {
        Self {
            repository: repository.to_path_buf(),
        }
    }

    pub(super) fn create_with(
        &self,
        load_key: impl Fn(&str) -> Result<Zeroizing<Vec<u8>>, String>,
        recovery_key: &[u8],
    ) -> Result<RecoveryKeyCreation, String> {
        let vault = VaultRepositoryPath::at(&self.repository);
        let git = vault.git();
        if RecoveryEnvelope::read(&self.repository)?.is_some() {
            return Err("This Vault already has a Recovery Key".to_string());
        }
        let mut manifest = vault.manifest()?;
        let previous_manifest = manifest.clone();
        let key = RepositoryKey::new(&self.repository, load_key).load(&manifest.vault_id)?;
        let envelope = RecoveryEnvelope::seal(&manifest.vault_id, recovery_key, &key)?;
        let directory = self.repository.join(RECOVERY_DIR);
        envelope.write(&directory)?;
        let finalization = (|| {
            manifest.version = Self::MANIFEST_VERSION;
            vault.write_manifest(&manifest)?;
            vault.validate_encrypted_worktree()?;
            git.commit("Add Vault Recovery Key")
        })();
        if let Err(error) = finalization {
            let _ = fs::remove_file(directory.join(RECOVERY_FILE));
            let _ = fs::remove_dir(&directory);
            let _ = vault.write_manifest(&previous_manifest);
            let _ = git.run(&["reset"]);
            return Err(error);
        }
        let mut pending_upload = false;
        if !git.optional(&["remote", "get-url", "origin"]).is_empty() {
            pending_upload = git
                .current_branch()
                .and_then(|branch| {
                    if branch.starts_with('-') {
                        return Err("invalid Vault branch name".to_string());
                    }
                    let refspec = format!("refs/heads/{branch}");
                    git.run(&["push", "-u", "--", "origin", &refspec])
                })
                .is_err();
        }
        Ok(RecoveryKeyCreation { pending_upload })
    }
}

impl RecoveryEnvelope {
    const FORMAT_VERSION: u32 = 1;
    const RECOVERY_AAD_PREFIX: &'static [u8] = b"vmux-vault-recovery-v1\0";
    const RECOVERY_KDF_PREFIX: &'static [u8] = b"vmux-vault-recovery-kdf-v1\0";

    fn seal(vault_id: &str, recovery_key: &[u8], key: &[u8]) -> Result<Self, String> {
        VaultCrypto::new(recovery_key)?;
        let wrapping_key = Self::derive_wrapping_key(recovery_key, vault_id)?;
        let wrapping_crypto = VaultCrypto::new(&*wrapping_key)?;
        Ok(Self {
            version: Self::FORMAT_VERSION,
            wrapped_key: wrapping_crypto.encrypt(&Self::aad(vault_id), key)?,
        })
    }

    fn open(&self, vault_id: &str, recovery_key: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        let wrapping_key = Self::derive_wrapping_key(recovery_key, vault_id)?;
        let key =
            VaultCrypto::new(&*wrapping_key)?.decrypt(&Self::aad(vault_id), &self.wrapped_key)?;
        VaultCrypto::new(&key)?;
        Ok(key)
    }

    fn write(&self, directory: &Path) -> Result<(), String> {
        vmux_path::AtomicFile::write_encoded(directory.join(RECOVERY_FILE), self, |envelope| {
            ser::to_string_pretty(envelope, PrettyConfig::new()).map(|source| format!("{source}\n"))
        })
        .map_err(|error| error.to_string())
    }

    fn derive_wrapping_key(
        recovery_key: &[u8],
        vault_id: &str,
    ) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
        VaultCrypto::new(recovery_key)?;
        let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, vault_id.as_bytes());
        let prk = salt.extract(recovery_key);
        let info = [Self::RECOVERY_KDF_PREFIX];
        let output = prk
            .expand(&info, RecoveryKeyLength)
            .map_err(|_| "failed to derive Vault Recovery Key".to_string())?;
        let mut key = Zeroizing::new([0_u8; KEY_LEN]);
        output
            .fill(&mut *key)
            .map_err(|_| "failed to derive Vault Recovery Key".to_string())?;
        Ok(key)
    }

    fn aad(vault_id: &str) -> Vec<u8> {
        let mut aad = Vec::with_capacity(Self::RECOVERY_AAD_PREFIX.len() + vault_id.len());
        aad.extend_from_slice(Self::RECOVERY_AAD_PREFIX);
        aad.extend_from_slice(vault_id.as_bytes());
        aad
    }

    pub(crate) fn read(repository: &Path) -> Result<Option<Self>, String> {
        let path = repository.join(RECOVERY_DIR).join(RECOVERY_FILE);
        let Some(envelope) = vmux_path::BoundedFile::read_optional_decoded_str(
            &path,
            crate::storage::VaultFile::MAX_FILE_BYTES,
            |source| ron::from_str::<Self>(source),
        )
        .map_err(|error| match error {
            vmux_path::FileCodecError::Decode(error) => {
                format!("invalid Vault Recovery Key recipient: {error}")
            }
            other => other.to_string(),
        })?
        else {
            return Ok(None);
        };
        if envelope.version != Self::FORMAT_VERSION {
            return Err("unsupported Vault Recovery Key recipient".to_string());
        }
        Ok(Some(envelope))
    }
}

pub(super) struct RepositoryKey<'a, F> {
    repository: &'a Path,
    load_key: F,
}

impl<'a, F: Fn(&str) -> Result<Zeroizing<Vec<u8>>, String>> RepositoryKey<'a, F> {
    pub(super) fn new(repository: &'a Path, load_key: F) -> Self {
        Self {
            repository,
            load_key,
        }
    }

    pub(super) fn load(&self, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        (self.load_key)(vault_id).map_err(|error| {
            let has_recovery = RecoveryEnvelope::read(self.repository)
                .is_ok_and(|envelope| envelope.is_some());
            if !has_recovery {
                "This Vault is locked on this device. No recovery method is registered. Open it on a device that can already unlock it, then add a Recovery Key."
                    .to_string()
            } else {
                error
            }
        })
    }
}
