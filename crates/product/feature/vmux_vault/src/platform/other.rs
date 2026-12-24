use std::fs::Metadata;
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

#[cfg(unix)]
use super::unix::UnixPlatform;
use super::{VaultKeyPlatform, VaultPlatform};
use crate::storage::keys::{KeyWriteReceipt, LOCKED};

pub(crate) struct Platform;

impl VaultPlatform for Platform {
    fn file_mode(metadata: &Metadata) -> u32 {
        #[cfg(unix)]
        {
            UnixPlatform::file_mode(metadata)
        }
        #[cfg(not(unix))]
        {
            let _ = metadata;
            0
        }
    }

    fn symlink_target(path: &Path) -> Result<Vec<u8>, String> {
        #[cfg(unix)]
        {
            UnixPlatform::symlink_target(path)
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Err("Vault symlinks are not supported on this platform".to_string())
        }
    }

    fn create_symlink(path: &Path, target: &[u8]) -> Result<(), String> {
        #[cfg(unix)]
        {
            UnixPlatform::create_symlink(path, target)
        }
        #[cfg(not(unix))]
        {
            let _ = (path, target);
            Err("Vault symlinks are not supported on this platform".to_string())
        }
    }

    fn hostname() -> Option<String> {
        #[cfg(unix)]
        {
            UnixPlatform::hostname()
        }
        #[cfg(not(unix))]
        {
            ["COMPUTERNAME", "HOSTNAME"].into_iter().find_map(|key| {
                std::env::var(key)
                    .ok()
                    .map(|device| device.trim().to_string())
                    .filter(|device| !device.is_empty())
            })
        }
    }
}

impl VaultKeyPlatform for Platform {
    type Context = ();

    fn create_key_context(_application_data: PathBuf) -> Self::Context {}

    fn read_key(_context: &Self::Context, _vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        Err(LOCKED.to_string())
    }

    fn observe_key(
        _context: &Self::Context,
        _vault_id: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        Ok(None)
    }

    fn generate_key(_len: usize) -> Result<Zeroizing<Vec<u8>>, String> {
        Err("Encrypted Vault key storage is not available on this platform".to_string())
    }

    fn write_key(
        _context: &Self::Context,
        _vault_id: &str,
        _key: &[u8],
    ) -> Result<KeyWriteReceipt, String> {
        Err("Encrypted Vault key storage is not available on this platform".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_without_fixture_returns_unavailable_error() {
        let Err(error) = Platform::write_key(&(), "vault-id", &[7u8; 32]) else {
            panic!("write must fail on unsupported platforms");
        };
        assert_eq!(
            error,
            "Encrypted Vault key storage is not available on this platform"
        );
    }
}
