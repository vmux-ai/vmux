use std::fmt::Write;
use std::path::PathBuf;
use zeroize::Zeroizing;

#[cfg(feature = "host")]
pub(crate) use super::key_port as port;

use super::snapshot::{KEY_LEN, VaultCrypto};
use crate::platform::{Platform, VaultKeyContext, VaultKeyPlatform};

pub(crate) const LOCKED: &str = "This Vault is locked on this device. Unlock it with a passkey.";

pub(super) trait KeyStore {
    fn load(&self, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String>;
}

#[derive(Clone)]
pub(crate) struct NativeKeyAccess {
    directory: PathBuf,
    context: VaultKeyContext,
    #[cfg(test)]
    fixture: Option<std::sync::Arc<dyn NativeKeyFixture>>,
}

impl NativeKeyAccess {
    pub(crate) fn current() -> Self {
        let application_data = vmux_profile::ProfilePaths::current().application_data();
        let directory = application_data.join(
            if cfg!(debug_assertions) && vmux_profile::SessionEnvironment::is_test() {
                "safe-storage-test"
            } else {
                "safe-storage"
            },
        );
        Self {
            directory,
            context: Platform::create_key_context(application_data),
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

    pub(crate) fn read(&self, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            return fixture.read(vault_id);
        }
        let key = Platform::read_key(&self.context, vault_id)?;
        VaultCrypto::new(&key)?;
        Ok(key)
    }

    pub(crate) fn observe(&self, vault_id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            return fixture.observe(vault_id);
        }
        let Some(key) = Platform::observe_key(&self.context, vault_id)? else {
            return Ok(None);
        };
        VaultCrypto::new(&key)?;
        Ok(Some(key))
    }

    pub(crate) fn generate(&self) -> Result<Zeroizing<Vec<u8>>, String> {
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            return fixture.generate();
        }
        Platform::generate_key(KEY_LEN)
    }

    pub(crate) fn write(&self, vault_id: &str, key: &[u8]) -> Result<KeyWriteReceipt, String> {
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            return fixture.write(vault_id, key);
        }
        VaultCrypto::new(key)?;
        Platform::write_key(&self.context, vault_id, key)
    }

    #[cfg(test)]
    pub(crate) fn fixture(
        directory: PathBuf,
        fixture: std::sync::Arc<dyn NativeKeyFixture>,
    ) -> Self {
        Self {
            context: Platform::create_key_context(directory.clone()),
            directory,
            fixture: Some(fixture),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct KeyWriteReceipt {
    pub(crate) created: bool,
}

#[cfg(test)]
pub(crate) trait NativeKeyFixture: Send + Sync {
    fn path(&self, vault_id: &str) -> PathBuf;
    fn read(&self, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String>;
    fn observe(&self, vault_id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String>;
    fn generate(&self) -> Result<Zeroizing<Vec<u8>>, String>;
    fn write(&self, vault_id: &str, key: &[u8]) -> Result<KeyWriteReceipt, String>;
}
