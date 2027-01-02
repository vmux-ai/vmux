use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::str;

#[cfg(feature = "host")]
use bevy_tasks::block_on;
use ring::hkdf;
use ring::rand::{SecureRandom, SystemRandom};
use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize};
#[cfg(feature = "host")]
use vmux_ecs::channel::ChannelSender;
use vmux_path::{AtomicEncoded, BoundedRegular, FileCodecError};
use zeroize::Zeroizing;

#[cfg(feature = "host")]
use super::key_port::LoadKeyRequest;
use super::repository::{EncryptedWorktree, GitRepository, VaultRepositoryPath};
use super::snapshot::{
    Hex, HexBytes, KEY_LEN, LocalEntry, MANIFEST_FILE, RemoteManifest, VaultCrypto,
};
use super::{Storage, VaultFile};
#[cfg(feature = "host")]
use crate::host::key::KeyPort;

pub(crate) const RECOVERY_DIR: &str = "keys/recovery";
pub(crate) const RECOVERY_FILE: &str = "default.ron";

const RECOVERY_FORMAT_VERSION: u32 = 1;
const RECOVERY_AAD_PREFIX: &[u8] = b"vmux-vault-recovery-v1\0";
const RECOVERY_KDF_PREFIX: &[u8] = b"vmux-vault-recovery-kdf-v1\0";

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

pub struct GeneratedRecoveryKey(pub(super) Zeroizing<[u8; KEY_LEN]>);

#[derive(Clone)]
pub struct Recovery {
    pub(super) repository: PathBuf,
}

impl hkdf::KeyType for RecoveryKeyLength {
    fn len(&self) -> usize {
        KEY_LEN
    }
}

impl TryFrom<()> for GeneratedRecoveryKey {
    type Error = String;

    fn try_from((): ()) -> Result<Self, String> {
        let mut bytes = Zeroizing::new([0_u8; KEY_LEN]);
        SystemRandom::new()
            .fill(bytes.as_mut())
            .map_err(|_| "failed to generate secure random data".to_string())?;
        Ok(Self(bytes))
    }
}

impl From<&GeneratedRecoveryKey> for Zeroizing<String> {
    fn from(key: &GeneratedRecoveryKey) -> Self {
        let encoded = String::from(Hex::from(key.0.as_slice()));
        let groups = encoded
            .as_bytes()
            .chunks(4)
            .map(|group| str::from_utf8(group).unwrap_or_default())
            .collect::<Vec<_>>();
        Zeroizing::new(format!("vmux-{}", groups.join("-")))
    }
}

impl From<[u8; KEY_LEN]> for GeneratedRecoveryKey {
    fn from(bytes: [u8; KEY_LEN]) -> Self {
        Self(Zeroizing::new(bytes))
    }
}

impl TryFrom<&str> for GeneratedRecoveryKey {
    type Error = String;

    fn try_from(source: &str) -> Result<Self, String> {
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
        let bytes: [u8; KEY_LEN] = key
            .try_into()
            .map_err(|_| "Invalid Vault Recovery Key".to_string())?;
        Ok(Self(Zeroizing::new(bytes)))
    }
}

impl Default for Recovery {
    fn default() -> Self {
        let storage = Storage::default();
        Self::from(&storage)
    }
}

impl From<&Storage> for Recovery {
    fn from(storage: &Storage) -> Self {
        Self {
            repository: storage.repository.clone(),
        }
    }
}

impl Recovery {
    const MANIFEST_VERSION: u32 = 3;
}

#[cfg(feature = "host")]
impl TryFrom<(&Recovery, GeneratedRecoveryKey, &KeyPort)> for RecoveryKeyCreation {
    type Error = String;

    fn try_from(
        (recovery, recovery_key, keys): (&Recovery, GeneratedRecoveryKey, &KeyPort),
    ) -> Result<Self, String> {
        Self::try_from((
            recovery,
            |vault_id: &str| {
                let (reply, response) = ChannelSender::bounded(1);
                keys.load
                    .send(LoadKeyRequest {
                        origin: keys.origin,
                        vault_id: vault_id.to_string(),
                        reply,
                    })
                    .map_err(|_| "Vault key operation retired".to_string())?;
                block_on(response.recv())
                    .ok_or_else(|| "Vault key operation retired".to_string())?
            },
            recovery_key.0.as_slice(),
        ))
    }
}

impl
    TryFrom<(
        &Recovery,
        &str,
        &mut Zeroizing<Vec<u8>>,
        &mut BTreeMap<String, LocalEntry>,
    )> for RemoteManifest
{
    type Error = String;

    fn try_from(
        (recovery, recovery_key, out_key, out_files): (
            &Recovery,
            &str,
            &mut Zeroizing<Vec<u8>>,
            &mut BTreeMap<String, LocalEntry>,
        ),
    ) -> Result<Self, String> {
        let recovery_key = GeneratedRecoveryKey::try_from(recovery_key)?;
        let vault = VaultRepositoryPath::from(recovery.repository.as_path());
        let manifest = Self::try_from(&vault)?;
        let envelope = Option::<RecoveryEnvelope>::try_from(&vault)?
            .ok_or_else(|| "This Vault has no Recovery Key".to_string())?;
        let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, manifest.vault_id.as_bytes());
        let prk = salt.extract(recovery_key.0.as_ref());
        let output = prk
            .expand(&[RECOVERY_KDF_PREFIX], RecoveryKeyLength)
            .map_err(|_| "failed to derive Vault Recovery Key".to_string())?;
        let mut wrapping_key = Zeroizing::new([0_u8; KEY_LEN]);
        output
            .fill(&mut *wrapping_key)
            .map_err(|_| "failed to derive Vault Recovery Key".to_string())?;
        let aad = [RECOVERY_AAD_PREFIX, manifest.vault_id.as_bytes()].concat();
        let key = Zeroizing::<Vec<u8>>::try_from(VaultCrypto {
            key: wrapping_key.as_ref(),
            aad: &aad,
            payload: &envelope.wrapped_key,
        })?;
        VaultCrypto::try_from(key.as_slice())?;
        let _ = Self::try_from((&vault, key.as_slice(), out_files))?;
        *out_key = key;
        Ok(manifest)
    }
}

impl<F: Fn(&str) -> Result<Zeroizing<Vec<u8>>, String>> TryFrom<(&Recovery, F, &[u8])>
    for RecoveryKeyCreation
{
    type Error = String;

    fn try_from((recovery, load_key, recovery_key): (&Recovery, F, &[u8])) -> Result<Self, String> {
        let vault = VaultRepositoryPath::from(recovery.repository.as_path());
        if Option::<RecoveryEnvelope>::try_from(&vault)?.is_some() {
            return Err("This Vault already has a Recovery Key".to_string());
        }
        let mut manifest = RemoteManifest::try_from(&vault)?;
        let previous_manifest = manifest.clone();
        let key = Zeroizing::<Vec<u8>>::try_from(RepositoryKey {
            repository: &recovery.repository,
            vault_id: &manifest.vault_id,
            load_key,
        })?;
        let envelope =
            RecoveryEnvelope::try_from((manifest.vault_id.as_str(), recovery_key, key.as_slice()))?;
        let directory = recovery.repository.join(RECOVERY_DIR);
        AtomicEncoded::try_from((
            directory.join(RECOVERY_FILE).as_path(),
            &envelope,
            |envelope: &RecoveryEnvelope| {
                ser::to_string_pretty(envelope, PrettyConfig::new())
                    .map(|source| format!("{source}\n"))
            },
        ))
        .map(|_| ())
        .map_err(|error| error.to_string())?;
        let git = |args: &[&str]| {
            String::try_from(GitRepository {
                root: recovery.repository.clone(),
                args: args.iter().map(|arg| (*arg).to_string()).collect(),
            })
        };
        let write_manifest = |m: &RemoteManifest| {
            AtomicEncoded::try_from((
                recovery.repository.join(MANIFEST_FILE).as_path(),
                m,
                |m: &RemoteManifest| {
                    ser::to_string_pretty(m, PrettyConfig::new())
                        .map(|source| format!("{source}\n"))
                },
            ))
            .map(|_| ())
            .map_err(|error| error.to_string())
        };
        let finalization = (|| {
            manifest.version = Recovery::MANIFEST_VERSION;
            write_manifest(&manifest)?;
            <()>::try_from(EncryptedWorktree(&recovery.repository))?;
            git(&["add", "--all"])?;
            if !git(&["status", "--porcelain"])?.is_empty() {
                git(&[
                    "-c",
                    "commit.gpgSign=false",
                    "commit",
                    "-m",
                    "Add Vault Recovery Key",
                ])?;
            }
            Ok(())
        })();
        if let Err(error) = finalization {
            let _ = fs::remove_file(directory.join(RECOVERY_FILE));
            let _ = fs::remove_dir(&directory);
            let _ = write_manifest(&previous_manifest);
            let _ = git(&["reset"]);
            return Err(error);
        }
        let mut pending_upload = false;
        if !git(&["remote", "get-url", "origin"])
            .unwrap_or_default()
            .is_empty()
        {
            pending_upload = git(&["branch", "--show-current"])
                .and_then(|branch| {
                    if branch.is_empty() {
                        return Err("Vault has no current branch".to_string());
                    }
                    if branch.starts_with('-') {
                        return Err("invalid Vault branch name".to_string());
                    }
                    let refspec = format!("refs/heads/{branch}");
                    git(&["push", "-u", "--", "origin", &refspec])
                })
                .is_err();
        }
        Ok(Self { pending_upload })
    }
}

impl TryFrom<(&str, &[u8], &[u8])> for RecoveryEnvelope {
    type Error = String;

    fn try_from((vault_id, recovery_key, key): (&str, &[u8], &[u8])) -> Result<Self, String> {
        VaultCrypto::try_from(recovery_key)?;
        let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, vault_id.as_bytes());
        let prk = salt.extract(recovery_key);
        let output = prk
            .expand(&[RECOVERY_KDF_PREFIX], RecoveryKeyLength)
            .map_err(|_| "failed to derive Vault Recovery Key".to_string())?;
        let mut wrapping_key = Zeroizing::new([0_u8; KEY_LEN]);
        output
            .fill(&mut *wrapping_key)
            .map_err(|_| "failed to derive Vault Recovery Key".to_string())?;
        let aad = [RECOVERY_AAD_PREFIX, vault_id.as_bytes()].concat();
        let wrapped_key = Vec::try_from(VaultCrypto {
            key: wrapping_key.as_ref(),
            aad: &aad,
            payload: key,
        })?;
        Ok(Self {
            version: RECOVERY_FORMAT_VERSION,
            wrapped_key,
        })
    }
}

impl TryFrom<&VaultRepositoryPath> for Option<RecoveryEnvelope> {
    type Error = String;

    fn try_from(vault: &VaultRepositoryPath) -> Result<Self, String> {
        let path = vault.root.join(RECOVERY_DIR).join(RECOVERY_FILE);
        let Some(envelope) =
            Option::<String>::try_from(BoundedRegular(path.as_ref(), VaultFile::MAX_FILE_BYTES))
                .map_err(FileCodecError::Io)
                .and_then(|opt| {
                    opt.map(|text| {
                        let source: &str = &text;
                        ({ ron::from_str::<RecoveryEnvelope>(source) })
                            .map_err(FileCodecError::Decode)
                    })
                    .transpose()
                })
                .map_err(|error| match error {
                    FileCodecError::Decode(error) => {
                        format!("invalid Vault Recovery Key recipient: {error}")
                    }
                    other => other.to_string(),
                })?
        else {
            return Ok(None);
        };
        if envelope.version != RECOVERY_FORMAT_VERSION {
            return Err("unsupported Vault Recovery Key recipient".to_string());
        }
        Ok(Some(envelope))
    }
}

pub(super) struct RepositoryKey<'a, F> {
    pub(super) repository: &'a Path,
    pub(super) vault_id: &'a str,
    pub(super) load_key: F,
}

impl<F: Fn(&str) -> Result<Zeroizing<Vec<u8>>, String>> TryFrom<RepositoryKey<'_, F>>
    for Zeroizing<Vec<u8>>
{
    type Error = String;

    fn try_from(key: RepositoryKey<'_, F>) -> Result<Self, String> {
        (key.load_key)(key.vault_id).map_err(|error| {
            let vault = VaultRepositoryPath::from(key.repository);
            let has_recovery = Option::<RecoveryEnvelope>::try_from(&vault)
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
