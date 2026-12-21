use std::fs::{Metadata, OpenOptions};
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use crate::storage::keys::KeyWriteReceipt;

#[cfg(target_os = "macos")]
pub(crate) use macos::Platform;
#[cfg(not(target_os = "macos"))]
pub(crate) use other::Platform;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod other;
#[cfg(unix)]
mod unix;

pub(crate) type VaultKeyContext = <Platform as VaultKeyPlatform>::Context;

pub(crate) trait VaultPlatform {
    fn apply_regular_read_flags(options: &mut OpenOptions);

    fn create_private_dir(path: &Path) -> Result<(), String>;

    fn apply_private_file_mode(options: &mut OpenOptions);

    fn file_mode(metadata: &Metadata) -> u32;

    fn symlink_target(path: &Path) -> Result<Vec<u8>, String>;

    fn create_symlink(path: &Path, target: &[u8]) -> Result<(), String>;

    fn hostname() -> Option<String>;

    fn conflict_label() -> String {
        let device = Self::hostname().unwrap_or_else(|| "device".to_string());
        let cleaned = device
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                    character
                } else {
                    '-'
                }
            })
            .collect::<String>();
        let trimmed = cleaned.trim_matches('-');
        let label_host = if trimmed.is_empty() {
            "device"
        } else {
            trimmed
        };
        format!(
            "{} {}",
            label_host,
            chrono::Local::now().format("%Y-%m-%d %H-%M-%S")
        )
    }
}

pub(crate) trait VaultKeyPlatform {
    type Context: Clone;

    fn create_key_context(application_data: PathBuf) -> Self::Context;

    fn read_key(context: &Self::Context, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String>;

    fn observe_key(
        context: &Self::Context,
        vault_id: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, String>;

    fn generate_key(len: usize) -> Result<Zeroizing<Vec<u8>>, String>;

    fn write_key(
        context: &Self::Context,
        vault_id: &str,
        key: &[u8],
    ) -> Result<KeyWriteReceipt, String>;
}
