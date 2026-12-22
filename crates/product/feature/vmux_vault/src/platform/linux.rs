use std::fs::{Metadata, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ring::rand::{SecureRandom, SystemRandom};
use vmux_profile::linux_secrets::{
    LinuxKeyringCommand, LinuxKeyringEnvironment, LinuxKeyringError, LinuxKeyringOutput,
    LinuxKeyringTarget, LinuxSecretText,
};
use zeroize::Zeroizing;

use super::unix::UnixPlatform;
use super::{LinuxCloudRoots, VaultKeyPlatform, VaultPlatform};
use crate::storage::keys::{KeyWriteReceipt, LOCKED, VaultCredentialTarget, VaultKeyBlob};

#[derive(Clone)]
pub(crate) struct LinuxKeyContext {
    service: String,
}

struct LinuxKeyringProcess<'a> {
    command: &'a LinuxKeyringCommand,
}

impl LinuxKeyringProcess<'_> {
    fn execute(
        &self,
        stdin_secret: Option<&LinuxSecretText>,
    ) -> Result<LinuxKeyringOutput, LinuxKeyringError> {
        let mut child = Command::new(self.command.program)
            .args(&self.command.args)
            .stdin(if stdin_secret.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    LinuxKeyringError::Unavailable(format!(
                        "{} is not installed or not on PATH",
                        self.command.program
                    ))
                } else {
                    LinuxKeyringError::LockedOrDenied(format!(
                        "failed to spawn {}: {error}",
                        self.command.program
                    ))
                }
            })?;
        if let Some(secret) = stdin_secret {
            let Some(mut stdin) = child.stdin.take() else {
                return Err(LinuxKeyringError::LockedOrDenied(format!(
                    "failed to open stdin for {}",
                    self.command.program
                )));
            };
            stdin
                .write_all(secret.as_str().as_bytes())
                .and_then(|()| stdin.write_all(b"\n"))
                .map_err(|error| {
                    LinuxKeyringError::LockedOrDenied(format!(
                        "failed to write secret to {}: {error}",
                        self.command.program
                    ))
                })?;
        }
        let output = child.wait_with_output().map_err(|error| {
            LinuxKeyringError::LockedOrDenied(format!(
                "failed waiting for {}: {error}",
                self.command.program
            ))
        })?;
        let stdout_bytes = Zeroizing::new(output.stdout);
        Ok(LinuxKeyringOutput {
            backend: self.command.backend,
            status_code: output.status.code(),
            stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

struct LinuxCredentialStore {
    target: LinuxKeyringTarget,
    env: LinuxKeyringEnvironment,
}

impl LinuxCredentialStore {
    fn for_vault(service: &str, vault_id: &str) -> Result<Self, String> {
        let target = VaultCredentialTarget::new(service, vault_id);
        let account = target.target_name()?;
        let label = format!(
            "{} ({})",
            vmux_profile::Product::keychain_label(),
            target.user_name()
        );
        let keyring_target =
            LinuxKeyringTarget::new(service, account, label).map_err(|error| error.to_string())?;
        Ok(Self {
            target: keyring_target,
            env: LinuxKeyringEnvironment::from_env(),
        })
    }

    fn read_raw(&self) -> Result<Option<Zeroizing<Vec<u8>>>, LinuxKeyringError> {
        let backends = self.env.planned_backends()?;
        let mut last_unavailable = None;
        for backend in backends {
            let command = self.target.lookup_command(backend);
            match (LinuxKeyringProcess { command: &command })
                .execute(None)
                .and_then(|output| output.parse_lookup())
            {
                Err(error) if error.is_unavailable() => last_unavailable = Some(error.to_string()),
                result => return result,
            }
        }
        let detail = last_unavailable.unwrap_or_else(|| "no keyring backend available".to_string());
        Err(self.env.unavailable_diagnostic(&detail))
    }

    fn write_raw(&self, blob: &[u8]) -> Result<(), LinuxKeyringError> {
        let backends = self.env.planned_backends()?;
        let secret = LinuxSecretText::from(blob);
        let mut last_unavailable = None;
        for backend in backends {
            let command = self.target.store_command(backend);
            match (LinuxKeyringProcess { command: &command })
                .execute(Some(&secret))
                .and_then(|output| output.parse_write())
            {
                Err(error) if error.is_unavailable() => last_unavailable = Some(error.to_string()),
                result => return result,
            }
        }
        let detail = last_unavailable.unwrap_or_else(|| "no keyring backend available".to_string());
        Err(self.env.unavailable_diagnostic(&detail))
    }
}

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

    fn cloud_storage_roots(provider: &str) -> Vec<PathBuf> {
        let roots = LinuxCloudRoots {
            home: std::env::var_os("HOME").map(PathBuf::from),
        };
        roots
            .candidates(provider)
            .into_iter()
            .filter(|root| root.is_dir())
            .collect()
    }
}

impl VaultKeyPlatform for Platform {
    type Context = LinuxKeyContext;

    fn create_key_context(_application_data: PathBuf) -> Self::Context {
        LinuxKeyContext {
            service: vmux_profile::Product::keychain_service().to_string(),
        }
    }

    fn read_key(context: &Self::Context, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let store = LinuxCredentialStore::for_vault(&context.service, vault_id)?;
        let raw = store
            .read_raw()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| LOCKED.to_string())?;
        VaultKeyBlob::try_from(raw.as_slice())?.key_for(vault_id)
    }

    fn observe_key(
        context: &Self::Context,
        vault_id: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        let store = LinuxCredentialStore::for_vault(&context.service, vault_id)?;
        let raw = match store.read_raw() {
            Ok(Some(raw)) => raw,
            Ok(None) => return Ok(None),
            Err(error) if error.is_locked_or_unavailable() => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        VaultKeyBlob::try_from(raw.as_slice())?
            .key_for(vault_id)
            .map(Some)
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
        let store = LinuxCredentialStore::for_vault(&context.service, vault_id)?;
        let blob = VaultKeyBlob::new(vault_id, key)?;
        let encoded = Zeroizing::<Vec<u8>>::from(&blob);
        let created = store
            .read_raw()
            .map_err(|error| error.to_string())?
            .is_none();
        store
            .write_raw(&encoded)
            .map_err(|error| error.to_string())?;
        Ok(KeyWriteReceipt { created })
    }
}
