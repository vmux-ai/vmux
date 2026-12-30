use std::path::PathBuf;

use bevy_ecs::prelude::Resource;
use zeroize::Zeroizing;

#[cfg(target_os = "linux")]
pub(crate) use linux::LinuxKeyContext as VaultKeyContext;
#[cfg(target_os = "macos")]
pub(crate) use vmux_profile::safe_storage::SafeStorageContext as VaultKeyContext;
#[cfg(target_os = "windows")]
pub(crate) use windows::WindowsKeyContext as VaultKeyContext;

use crate::storage::keys::KeyWriteReceipt;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod other;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) type VaultKeyContext = ();

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct VaultEnvConfig {
    pub home_dir: Option<PathBuf>,
    pub onedrive: Option<PathBuf>,
    pub onedrive_commercial: Option<PathBuf>,
    pub onedrive_consumer: Option<PathBuf>,
}

#[derive(Clone, Copy)]
pub(crate) struct FileMode(pub(crate) u32);

pub(crate) struct SymlinkTarget(pub(crate) Vec<u8>);

#[derive(Clone, Copy)]
pub(crate) struct CreatedSymlink(pub(crate) ());

pub(crate) struct HostDeviceName(pub(crate) Option<String>);

#[derive(Clone, Copy)]
pub(crate) struct CloudStorageQuery<'a>(pub(crate) &'a str, pub(crate) &'a VaultEnvConfig);

pub(crate) struct CreatedVaultKeyContext(pub(crate) VaultKeyContext);

pub(crate) struct VaultKeyRead(pub(crate) Zeroizing<Vec<u8>>);

pub(crate) struct VaultKeyObserved(pub(crate) Option<Zeroizing<Vec<u8>>>);

pub(crate) struct GeneratedVaultKey(pub(crate) Zeroizing<Vec<u8>>);

#[derive(Clone, Copy)]
pub(crate) struct VaultKeyWritten(pub(crate) KeyWriteReceipt);

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy)]
pub(crate) struct WindowsCloudRoots<'a>(pub(crate) &'a str, pub(crate) &'a VaultEnvConfig);

#[cfg(any(target_os = "windows", test))]
impl From<WindowsCloudRoots<'_>> for Vec<PathBuf> {
    fn from(WindowsCloudRoots(provider, env): WindowsCloudRoots<'_>) -> Self {
        let mut roots = Vec::new();
        match provider {
            "OneDrive" => {
                for candidate in [
                    env.onedrive.as_ref(),
                    env.onedrive_commercial.as_ref(),
                    env.onedrive_consumer.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    if !candidate.as_os_str().is_empty() {
                        roots.push(candidate.clone());
                    }
                }
                if let Some(home) = &env.home_dir {
                    roots.push(home.join("OneDrive"));
                }
            }
            "Dropbox" => {
                if let Some(home) = &env.home_dir {
                    roots.push(home.join("Dropbox"));
                }
            }
            "Google Drive" => {
                if let Some(home) = &env.home_dir {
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

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Copy)]
pub(crate) struct LinuxCloudRoots<'a>(pub(crate) &'a str, pub(crate) &'a VaultEnvConfig);

#[cfg(any(target_os = "linux", test))]
impl From<LinuxCloudRoots<'_>> for Vec<PathBuf> {
    fn from(LinuxCloudRoots(provider, env): LinuxCloudRoots<'_>) -> Self {
        let Some(home) = env
            .home_dir
            .as_ref()
            .filter(|path| !path.as_os_str().is_empty())
        else {
            return Vec::new();
        };
        match provider {
            "Dropbox" => vec![home.join("Dropbox")],
            "Nextcloud" => vec![home.join("Nextcloud")],
            "OneDrive" => vec![home.join("OneDrive")],
            "Google Drive" => vec![home.join("Google Drive")],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_profile::linux_secrets::{
        LinuxKeyringBackend, LinuxKeyringCommand, LinuxKeyringTarget, LinuxSecretBytes,
        LinuxSecretText,
    };

    use super::*;
    use crate::storage::keys::{VaultCredentialTarget, VaultKeyBlob};

    #[test]
    fn windows_cloud_roots_resolves_onedrive_dropbox_and_google_drive_candidates() {
        let home = PathBuf::from(r"C:\Users\alice");
        let consumer = home.join("OneDrive");
        let commercial = home.join("OneDrive - Acme");
        let env = VaultEnvConfig {
            home_dir: Some(home.clone()),
            onedrive: Some(commercial.clone()),
            onedrive_commercial: Some(commercial.clone()),
            onedrive_consumer: Some(consumer.clone()),
        };
        let onedrive = Vec::from(WindowsCloudRoots("OneDrive", &env));
        assert!(onedrive.contains(&commercial));
        assert!(onedrive.contains(&consumer));
        assert_eq!(onedrive.len(), 2);

        assert_eq!(
            Vec::from(WindowsCloudRoots("Dropbox", &env)),
            vec![home.join("Dropbox")]
        );
        assert_eq!(
            Vec::from(WindowsCloudRoots("Google Drive", &env)),
            vec![home.join("Google Drive"), home.join("My Drive")]
        );
        assert!(Vec::from(WindowsCloudRoots("Unknown", &env)).is_empty());
    }

    #[test]
    fn linux_cloud_roots_resolves_dropbox_nextcloud_onedrive_and_google_drive_candidates() {
        let home = PathBuf::from("/home/alice");
        let env = VaultEnvConfig {
            home_dir: Some(home.clone()),
            ..VaultEnvConfig::default()
        };
        assert_eq!(
            Vec::from(LinuxCloudRoots("Dropbox", &env)),
            vec![home.join("Dropbox")]
        );
        assert_eq!(
            Vec::from(LinuxCloudRoots("Nextcloud", &env)),
            vec![home.join("Nextcloud")]
        );
        assert_eq!(
            Vec::from(LinuxCloudRoots("OneDrive", &env)),
            vec![home.join("OneDrive")]
        );
        assert_eq!(
            Vec::from(LinuxCloudRoots("Google Drive", &env)),
            vec![home.join("Google Drive")]
        );
        assert!(Vec::from(LinuxCloudRoots("Unknown", &env)).is_empty());

        let missing = VaultEnvConfig::default();
        assert!(Vec::from(LinuxCloudRoots("Dropbox", &missing)).is_empty());

        let empty = VaultEnvConfig {
            home_dir: Some(PathBuf::new()),
            ..VaultEnvConfig::default()
        };
        assert!(Vec::from(LinuxCloudRoots("Nextcloud", &empty)).is_empty());
    }

    #[test]
    fn linux_vault_keyring_target_and_blob_round_trip_through_secret_text_codec() {
        let target = VaultCredentialTarget {
            service: "ai.vmux.safe-storage".into(),
            vault_id: "work.vault".into(),
        };
        let account = String::try_from(&target).unwrap();
        let keyring_target =
            LinuxKeyringTarget::try_from(("ai.vmux.safe-storage", &account, "Vmux Safe Storage"))
                .unwrap();
        let store_cmd =
            LinuxKeyringCommand::from((&keyring_target, LinuxKeyringBackend::SecretService, true));
        assert_eq!(store_cmd.program, "secret-tool");
        assert_eq!(store_cmd.args[3], "ai.vmux.safe-storage");
        assert_eq!(store_cmd.args[5], account);

        let key = [0x9au8; 32];
        let blob = VaultKeyBlob::try_from(("work.vault", key.as_slice())).unwrap();
        let encoded_blob = Zeroizing::<Vec<u8>>::from(&blob);
        let armored = LinuxSecretText::from(encoded_blob.as_slice());
        let decoded_blob =
            Zeroizing::<Vec<u8>>::from(LinuxSecretBytes::try_from(armored.as_ref()).unwrap());
        let decoded = VaultKeyBlob::try_from(decoded_blob.as_slice()).unwrap();
        let recovered = VaultKeyRead::try_from((&decoded, "work.vault")).unwrap().0;
        assert_eq!(recovered.as_slice(), &key);
    }
}
