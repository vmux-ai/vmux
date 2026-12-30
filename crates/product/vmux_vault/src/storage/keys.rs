use std::fmt::Write;
use std::path::PathBuf;
use std::str;
#[cfg(test)]
use std::sync::Arc;

use vmux_profile::safe_storage::SafeStorageName;
use zeroize::Zeroizing;

#[cfg(feature = "host")]
pub(crate) use super::key_port as port;

use super::snapshot::{KEY_LEN, VaultCrypto};
use crate::platform::{
    CreatedVaultKeyContext, GeneratedVaultKey, VaultKeyContext, VaultKeyObserved, VaultKeyRead,
    VaultKeyWritten,
};

pub(crate) const LOCKED: &str = "This Vault is locked on this device. Unlock it with a passkey.";

#[derive(Clone)]
pub(crate) struct NativeKeyAccess {
    directory: PathBuf,
    context: VaultKeyContext,
    #[cfg(test)]
    fixture: Option<Arc<dyn NativeKeyFixture>>,
}

impl Default for NativeKeyAccess {
    fn default() -> Self {
        let application_data = vmux_profile::Paths::current().application_data();
        let directory = application_data.join(
            if cfg!(debug_assertions) && vmux_profile::SessionEnvironment::is_test() {
                "safe-storage-test"
            } else {
                "safe-storage"
            },
        );
        Self {
            directory,
            context: CreatedVaultKeyContext::from(application_data).0,
            #[cfg(test)]
            fixture: None,
        }
    }
}

impl NativeKeyAccess {
    pub(crate) fn path(&self, vault_id: &str) -> PathBuf {
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            return fixture.path(vault_id);
        }
        let mut name = String::with_capacity(vault_id.len() * 2);
        for byte in vault_id.as_bytes() {
            let _ = write!(name, "{byte:02x}");
        }
        self.directory.join("vault").join(format!("{name}.bin"))
    }

    #[cfg(test)]
    pub(crate) fn fixture(directory: PathBuf, fixture: Arc<dyn NativeKeyFixture>) -> Self {
        Self {
            context: CreatedVaultKeyContext::from(directory.clone()).0,
            directory,
            fixture: Some(fixture),
        }
    }
}

impl TryFrom<(&NativeKeyAccess, &str)> for VaultKeyRead {
    type Error = String;

    fn try_from((access, vault_id): (&NativeKeyAccess, &str)) -> Result<Self, String> {
        #[cfg(test)]
        if let Some(fixture) = &access.fixture {
            return fixture.read(vault_id).map(Self);
        }
        let key = Self::try_from((&access.context, vault_id))?.0;
        VaultCrypto::try_from(key.as_slice())?;
        Ok(Self(key))
    }
}

impl TryFrom<(&NativeKeyAccess, &str)> for VaultKeyObserved {
    type Error = String;

    fn try_from((access, vault_id): (&NativeKeyAccess, &str)) -> Result<Self, String> {
        #[cfg(test)]
        if let Some(fixture) = &access.fixture {
            return fixture.observe(vault_id).map(Self);
        }
        let Some(key) = Self::try_from((&access.context, vault_id))?.0 else {
            return Ok(Self(None));
        };
        VaultCrypto::try_from(key.as_slice())?;
        Ok(Self(Some(key)))
    }
}

impl TryFrom<&NativeKeyAccess> for GeneratedVaultKey {
    type Error = String;

    fn try_from(_access: &NativeKeyAccess) -> Result<Self, String> {
        #[cfg(test)]
        if let Some(fixture) = &_access.fixture {
            return fixture.generate().map(Self);
        }
        Self::try_from(KEY_LEN)
    }
}

impl TryFrom<(&NativeKeyAccess, &str, &[u8])> for VaultKeyWritten {
    type Error = String;

    fn try_from((access, vault_id, key): (&NativeKeyAccess, &str, &[u8])) -> Result<Self, String> {
        #[cfg(test)]
        if let Some(fixture) = &access.fixture {
            return fixture.write(vault_id, key).map(Self);
        }
        VaultCrypto::try_from(key)?;
        Self::try_from((&access.context, vault_id, key))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct KeyWriteReceipt {
    pub(crate) created: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultCredentialTarget {
    pub service: String,
    pub vault_id: String,
}

impl TryFrom<&VaultCredentialTarget> for String {
    type Error = String;

    fn try_from(target: &VaultCredentialTarget) -> Result<Self, Self::Error> {
        let service = target.service.trim();
        let vault_id = target.vault_id.trim();
        if service.is_empty() || vault_id.is_empty() {
            return Err("Vault credential target requires non-empty service and vault id".into());
        }
        if service.contains('\0') || vault_id.contains('\0') {
            return Err("Vault credential target cannot contain nul bytes".into());
        }
        let encoded = SafeStorageName::of(vault_id);
        Ok(format!("{service}:vault:{encoded}"))
    }
}

pub struct VaultKeyBlob {
    vault_id: String,
    key: Zeroizing<Vec<u8>>,
}

impl VaultKeyBlob {
    const MAGIC: &'static [u8] = b"vmux-vault-key-v1\0";
}

impl TryFrom<(&str, &[u8])> for VaultKeyBlob {
    type Error = String;

    fn try_from((vault_id, key): (&str, &[u8])) -> Result<Self, Self::Error> {
        if vault_id.is_empty() || vault_id.len() > u16::MAX as usize {
            return Err("invalid Vault id for credential blob".into());
        }
        VaultCrypto::try_from(key)?;
        Ok(Self {
            vault_id: vault_id.to_string(),
            key: Zeroizing::new(key.to_vec()),
        })
    }
}

impl TryFrom<(&VaultKeyBlob, &str)> for VaultKeyRead {
    type Error = String;

    fn try_from((blob, expected_vault_id): (&VaultKeyBlob, &str)) -> Result<Self, Self::Error> {
        if blob.vault_id != expected_vault_id {
            return Err("Vault credential blob does not match expected Vault id".into());
        }
        Ok(Self(Zeroizing::new(blob.key.to_vec())))
    }
}

impl From<&VaultKeyBlob> for Zeroizing<Vec<u8>> {
    fn from(blob: &VaultKeyBlob) -> Self {
        let id_bytes = blob.vault_id.as_bytes();
        let id_len = (id_bytes.len() as u16).to_le_bytes();
        let mut out = Zeroizing::new(Vec::with_capacity(
            VaultKeyBlob::MAGIC.len() + id_len.len() + id_bytes.len() + blob.key.len(),
        ));
        out.extend_from_slice(VaultKeyBlob::MAGIC);
        out.extend_from_slice(&id_len);
        out.extend_from_slice(id_bytes);
        out.extend_from_slice(&blob.key);
        out
    }
}

impl TryFrom<&[u8]> for VaultKeyBlob {
    type Error = String;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        let Some(rest) = bytes.strip_prefix(Self::MAGIC) else {
            return Err("invalid Vault credential blob header".into());
        };
        if rest.len() < 2 {
            return Err("truncated Vault credential blob".into());
        }
        let id_len = u16::from_le_bytes([rest[0], rest[1]]) as usize;
        let payload = &rest[2..];
        if payload.len() != id_len + KEY_LEN {
            return Err("invalid Vault credential blob length".into());
        }
        let (id_bytes, key_bytes) = payload.split_at(id_len);
        let stored_id = str::from_utf8(id_bytes)
            .map_err(|_| "invalid UTF-8 Vault id in credential blob".to_string())?;
        Self::try_from((stored_id, key_bytes))
    }
}

#[cfg(test)]
pub(crate) trait NativeKeyFixture: Send + Sync {
    fn path(&self, vault_id: &str) -> PathBuf;
    fn read(&self, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String>;
    fn observe(&self, vault_id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String>;
    fn generate(&self) -> Result<Zeroizing<Vec<u8>>, String>;
    fn write(&self, vault_id: &str, key: &[u8]) -> Result<KeyWriteReceipt, String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_target_name_is_deterministic_injective_and_bounded() {
        let a = String::try_from(&VaultCredentialTarget {
            service: "ai.vmux.safe-storage".into(),
            vault_id: "work.vault".into(),
        })
        .unwrap();
        let b = String::try_from(&VaultCredentialTarget {
            service: "ai.vmux.safe-storage".into(),
            vault_id: "work-vault".into(),
        })
        .unwrap();
        assert_ne!(a, b);
        assert!(a.starts_with("ai.vmux.safe-storage:vault:"));
        assert!(a.is_ascii());

        let long_id = format!("vault-{}", "segment-".repeat(30));
        let long_target = String::try_from(&VaultCredentialTarget {
            service: "ai.vmux.safe-storage".into(),
            vault_id: long_id,
        })
        .unwrap();
        assert!(long_target.len() < 128);
        assert!(
            String::try_from(&VaultCredentialTarget {
                service: String::new(),
                vault_id: "vault-1".into(),
            })
            .is_err()
        );
        assert!(
            String::try_from(&VaultCredentialTarget {
                service: "svc".into(),
                vault_id: "   ".into(),
            })
            .is_err()
        );
        assert!(
            String::try_from(&VaultCredentialTarget {
                service: "svc".into(),
                vault_id: "a\0b".into(),
            })
            .is_err()
        );
    }

    #[test]
    fn vault_key_blob_round_trips_and_rejects_mismatched_or_corrupt_payloads() {
        let key = [0x42u8; KEY_LEN];
        let blob = VaultKeyBlob::try_from(("vault-abc", key.as_slice())).unwrap();
        let encoded = Zeroizing::<Vec<u8>>::from(&blob);
        let parsed = VaultKeyBlob::try_from(encoded.as_slice()).unwrap();
        let decoded = VaultKeyRead::try_from((&parsed, "vault-abc")).unwrap().0;
        assert_eq!(decoded.as_slice(), &key);

        let mismatched = VaultKeyBlob::try_from(encoded.as_slice()).unwrap();
        assert!(VaultKeyRead::try_from((&mismatched, "vault-other")).is_err());
        assert!(VaultKeyBlob::try_from(b"wrong-magic".as_slice()).is_err());
        assert!(VaultKeyBlob::try_from(&encoded[..encoded.len() - 1]).is_err());
        assert!(VaultKeyBlob::try_from(("", key.as_slice())).is_err());
        assert!(VaultKeyBlob::try_from(("vault-abc", [1u8; 16].as_slice())).is_err());
    }
}
