use std::fs::{Metadata, OpenOptions};
use std::path::{Path, PathBuf};

use ring::rand::{SecureRandom, SystemRandom};
use vmux_profile::safe_storage::{SafeStorage, SafeStorageContext, SafeStorageName};
use zeroize::Zeroizing;

use super::unix::UnixPlatform;
use super::{VaultKeyPlatform, VaultPlatform};
use crate::storage::keys::{KeyWriteReceipt, LOCKED};

pub(crate) struct Platform;

impl VaultPlatform for Platform {
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        UnixPlatform::apply_regular_read_flags(options);
    }

    fn create_private_dir(path: &Path) -> Result<(), String> {
        UnixPlatform::create_private_dir(path)
    }

    fn apply_private_file_mode(options: &mut OpenOptions) {
        UnixPlatform::apply_private_file_mode(options);
    }

    fn file_mode(metadata: &Metadata) -> u32 {
        UnixPlatform::file_mode(metadata)
    }

    fn symlink_target(path: &Path) -> Result<Vec<u8>, String> {
        UnixPlatform::symlink_target(path)
    }

    fn create_symlink(path: &Path, target: &[u8]) -> Result<(), String> {
        UnixPlatform::create_symlink(path, target)
    }

    fn hostname() -> Option<String> {
        UnixPlatform::hostname()
    }
}

impl VaultKeyPlatform for Platform {
    type Context = SafeStorageContext;

    fn create_key_context(application_data: PathBuf) -> Self::Context {
        SafeStorageContext::at(application_data)
    }

    fn read_key(context: &Self::Context, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let file = context.protected_file(
            PathBuf::from("vault").join(format!("{}.bin", SafeStorageName::of(vault_id))),
        );
        let envelope = file
            .read()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| LOCKED.to_string())?;
        SafeStorage::unwrap_vault_key(context, vault_id, &envelope)
            .map_err(|error| error.to_string())
    }

    fn observe_key(
        context: &Self::Context,
        vault_id: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        let file = context.protected_file(
            PathBuf::from("vault").join(format!("{}.bin", SafeStorageName::of(vault_id))),
        );
        let Some(envelope) = file.read().map_err(|error| error.to_string())? else {
            return Ok(None);
        };
        SafeStorage::unwrap_vault_key_silent(context, vault_id, &envelope)
            .map_err(|error| error.to_string())
    }

    fn generate_key(len: usize) -> Result<Zeroizing<Vec<u8>>, String> {
        let mut key = Zeroizing::new(vec![0_u8; len]);
        SystemRandom::new()
            .fill(&mut key)
            .map_err(|_| "failed to generate Vault encryption key".to_string())?;
        Ok(key)
    }

    fn write_key(
        context: &Self::Context,
        vault_id: &str,
        key: &[u8],
    ) -> Result<KeyWriteReceipt, String> {
        let file = context.protected_file(
            PathBuf::from("vault").join(format!("{}.bin", SafeStorageName::of(vault_id))),
        );
        let created = file.read().map_err(|error| error.to_string())?.is_none();
        let envelope = SafeStorage::wrap_vault_key(context, vault_id, key)
            .map_err(|error| error.to_string())?;
        file.write(&envelope).map_err(|error| error.to_string())?;
        Ok(KeyWriteReceipt { created })
    }
}
