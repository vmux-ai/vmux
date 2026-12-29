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

impl NativeKeyAccess {
    pub(crate) fn current() -> Self {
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
    service: String,
    vault_id: String,
}

impl VaultCredentialTarget {
    pub fn new(service: impl Into<String>, vault_id: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            vault_id: vault_id.into(),
        }
    }

    pub fn target_name(&self) -> Result<String, String> {
        let service = self.service.trim();
        let vault_id = self.vault_id.trim();
        if service.is_empty() || vault_id.is_empty() {
            return Err("Vault credential target requires non-empty service and vault id".into());
        }
        if service.contains('\0') || vault_id.contains('\0') {
            return Err("Vault credential target cannot contain nul bytes".into());
        }
        let encoded = SafeStorageName::of(vault_id);
        Ok(format!("{service}:vault:{encoded}"))
    }

    pub fn user_name(&self) -> &str {
        self.vault_id.trim()
    }
}

pub struct VaultKeyBlob {
    vault_id: String,
    key: Zeroizing<Vec<u8>>,
}

impl VaultKeyBlob {
    const MAGIC: &'static [u8] = b"vmux-vault-key-v1\0";

    pub fn new(vault_id: impl Into<String>, key: &[u8]) -> Result<Self, String> {
        let vault_id = vault_id.into();
        if vault_id.is_empty() || vault_id.len() > u16::MAX as usize {
            return Err("invalid Vault id for credential blob".into());
        }
        VaultCrypto::try_from(key)?;
        Ok(Self {
            vault_id,
            key: Zeroizing::new(key.to_vec()),
        })
    }

    pub fn key_for(&self, expected_vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        if self.vault_id != expected_vault_id {
            return Err("Vault credential blob does not match expected Vault id".into());
        }
        Ok(Zeroizing::new(self.key.to_vec()))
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
        Self::new(stored_id, key_bytes)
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
        let a = VaultCredentialTarget::new("ai.vmux.safe-storage", "work.vault")
            .target_name()
            .unwrap();
        let b = VaultCredentialTarget::new("ai.vmux.safe-storage", "work-vault")
            .target_name()
            .unwrap();
        assert_ne!(a, b);
        assert!(a.starts_with("ai.vmux.safe-storage:vault:"));
        assert!(a.is_ascii());

        let long_id = format!("vault-{}", "segment-".repeat(30));
        let long_target = VaultCredentialTarget::new("ai.vmux.safe-storage", &long_id)
            .target_name()
            .unwrap();
        assert!(long_target.len() < 128);
        assert!(
            VaultCredentialTarget::new("", "vault-1")
                .target_name()
                .is_err()
        );
        assert!(
            VaultCredentialTarget::new("svc", "   ")
                .target_name()
                .is_err()
        );
        assert!(
            VaultCredentialTarget::new("svc", "a\0b")
                .target_name()
                .is_err()
        );
    }

    #[test]
    fn vault_key_blob_round_trips_and_rejects_mismatched_or_corrupt_payloads() {
        let key = [0x42u8; KEY_LEN];
        let blob = VaultKeyBlob::new("vault-abc", &key).unwrap();
        let encoded = Zeroizing::<Vec<u8>>::from(&blob);
        let decoded = VaultKeyBlob::try_from(encoded.as_slice())
            .unwrap()
            .key_for("vault-abc")
            .unwrap();
        assert_eq!(decoded.as_slice(), &key);

        assert!(
            VaultKeyBlob::try_from(encoded.as_slice())
                .unwrap()
                .key_for("vault-other")
                .is_err()
        );
        assert!(VaultKeyBlob::try_from(b"wrong-magic".as_slice()).is_err());
        assert!(VaultKeyBlob::try_from(&encoded[..encoded.len() - 1]).is_err());
        assert!(VaultKeyBlob::new("", &key).is_err());
        assert!(VaultKeyBlob::new("vault-abc", &[1u8; 16]).is_err());
    }
}
