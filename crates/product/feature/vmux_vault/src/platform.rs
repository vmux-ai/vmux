use std::fs::{Metadata, OpenOptions};
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use crate::storage::keys::KeyWriteReceipt;

#[cfg(target_os = "macos")]
pub(crate) use macos::Platform;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) use other::Platform;
#[cfg(target_os = "windows")]
pub(crate) use windows::Platform;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod other;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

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

    fn cloud_storage_roots(provider: &str) -> Vec<PathBuf> {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return Vec::new();
        };
        let prefixes: &[&str] = match provider {
            "Google Drive" => &["GoogleDrive"],
            "Dropbox" => &["Dropbox"],
            "OneDrive" => &["OneDrive"],
            _ => return Vec::new(),
        };
        let mut roots = std::fs::read_dir(home.join("Library/CloudStorage"))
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

#[cfg(any(target_os = "windows", test))]
pub(crate) struct WindowsCloudRoots {
    pub(crate) home: Option<PathBuf>,
    pub(crate) onedrive: Option<PathBuf>,
    pub(crate) onedrive_commercial: Option<PathBuf>,
    pub(crate) onedrive_consumer: Option<PathBuf>,
}

#[cfg(any(target_os = "windows", test))]
impl WindowsCloudRoots {
    pub(crate) fn candidates(&self, provider: &str) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        match provider {
            "OneDrive" => {
                for candidate in [
                    self.onedrive.as_ref(),
                    self.onedrive_commercial.as_ref(),
                    self.onedrive_consumer.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    if !candidate.as_os_str().is_empty() {
                        roots.push(candidate.clone());
                    }
                }
                if let Some(home) = &self.home {
                    roots.push(home.join("OneDrive"));
                }
            }
            "Dropbox" => {
                if let Some(home) = &self.home {
                    roots.push(home.join("Dropbox"));
                }
            }
            "Google Drive" => {
                if let Some(home) = &self.home {
                    roots.push(home.join("Google Drive"));
                    roots.push(home.join("My Drive"));
                }
            }
            _ => return Vec::new(),
        }
        roots.sort();
        roots.dedup();
        roots
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_cloud_roots_resolves_onedrive_dropbox_and_google_drive_candidates() {
        let home = PathBuf::from(r"C:\Users\alice");
        let consumer = home.join("OneDrive");
        let commercial = home.join("OneDrive - Acme");
        let env = WindowsCloudRoots {
            home: Some(home.clone()),
            onedrive: Some(commercial.clone()),
            onedrive_commercial: Some(commercial.clone()),
            onedrive_consumer: Some(consumer.clone()),
        };
        let onedrive = env.candidates("OneDrive");
        assert!(onedrive.contains(&commercial));
        assert!(onedrive.contains(&consumer));
        assert_eq!(onedrive.len(), 2);

        assert_eq!(env.candidates("Dropbox"), vec![home.join("Dropbox")]);
        assert_eq!(
            env.candidates("Google Drive"),
            vec![home.join("Google Drive"), home.join("My Drive")]
        );
        assert!(env.candidates("Unknown").is_empty());
    }
}
