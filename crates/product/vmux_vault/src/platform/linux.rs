use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use ring::rand::{SecureRandom, SystemRandom};
use vmux_path::UserHome;
use vmux_profile::Product;
use vmux_profile::linux_secrets::{
    LinuxKeyringBackend, LinuxKeyringCommand, LinuxKeyringEnvironment, LinuxKeyringError,
    LinuxKeyringOutput, LinuxKeyringTarget, LinuxSecretText,
};
use zeroize::Zeroizing;

use super::{
    CloudStorageQuery, CreatedVaultKeyContext, GeneratedVaultKey, LinuxCloudRoots, VaultEnvConfig,
    VaultKeyContext, VaultKeyObserved, VaultKeyRead, VaultKeyWritten,
};
use crate::storage::keys::{KeyWriteReceipt, LOCKED, VaultCredentialTarget, VaultKeyBlob};

#[derive(Clone)]
pub(crate) struct LinuxKeyContext {
    service: String,
}

struct LinuxKeyringProcess<'a> {
    command: &'a LinuxKeyringCommand,
    stdin_secret: Option<&'a LinuxSecretText>,
}

impl TryFrom<LinuxKeyringProcess<'_>> for LinuxKeyringOutput {
    type Error = LinuxKeyringError;

    fn try_from(process: LinuxKeyringProcess<'_>) -> Result<Self, Self::Error> {
        let mut child = Command::new(process.command.program)
            .args(&process.command.args)
            .stdin(if process.stdin_secret.is_some() {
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
                        process.command.program
                    ))
                } else {
                    LinuxKeyringError::LockedOrDenied(format!(
                        "failed to spawn {}: {error}",
                        process.command.program
                    ))
                }
            })?;
        if let Some(secret) = process.stdin_secret {
            let Some(mut stdin) = child.stdin.take() else {
                return Err(LinuxKeyringError::LockedOrDenied(format!(
                    "failed to open stdin for {}",
                    process.command.program
                )));
            };
            stdin
                .write_all(secret.as_ref().as_bytes())
                .and_then(|()| stdin.write_all(b"\n"))
                .map_err(|error| {
                    LinuxKeyringError::LockedOrDenied(format!(
                        "failed to write secret to {}: {error}",
                        process.command.program
                    ))
                })?;
        }
        let output = child.wait_with_output().map_err(|error| {
            LinuxKeyringError::LockedOrDenied(format!(
                "failed waiting for {}: {error}",
                process.command.program
            ))
        })?;
        let stdout_bytes = Zeroizing::new(output.stdout);
        Ok(Self {
            backend: process.command.backend,
            status_code: output.status.code(),
            stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

struct LinuxCredentialStore<'a> {
    vault_id: &'a str,
    target: LinuxKeyringTarget,
    env: LinuxKeyringEnvironment,
}

impl<'a> TryFrom<(&str, &'a str)> for LinuxCredentialStore<'a> {
    type Error = String;

    fn try_from((service, vault_id): (&str, &'a str)) -> Result<Self, Self::Error> {
        let target = VaultCredentialTarget {
            service: service.to_string(),
            vault_id: vault_id.to_string(),
        };
        let account = String::try_from(&target)?;
        let label = format!("{} ({})", Product::KEYCHAIN_LABEL, target.vault_id.trim());
        let keyring_target = LinuxKeyringTarget::try_from((service, account, label))
            .map_err(|error| error.to_string())?;
        Ok(Self {
            vault_id,
            target: keyring_target,
            env: LinuxKeyringEnvironment::from(()),
        })
    }
}

impl TryFrom<&LinuxCredentialStore<'_>> for Option<Zeroizing<Vec<u8>>> {
    type Error = LinuxKeyringError;

    fn try_from(store: &LinuxCredentialStore<'_>) -> Result<Self, Self::Error> {
        let backends = Vec::<LinuxKeyringBackend>::try_from(&store.env)?;
        let mut last_unavailable = None;
        for backend in backends {
            let command = LinuxKeyringCommand::from((&store.target, backend));
            match LinuxKeyringOutput::try_from(LinuxKeyringProcess {
                command: &command,
                stdin_secret: None,
            })
            .and_then(|output| Self::try_from(&output))
            {
                Err(LinuxKeyringError::Unavailable(message)) => last_unavailable = Some(message),
                result => return result,
            }
        }
        let detail = last_unavailable.unwrap_or_else(|| "no keyring backend available".to_string());
        Err(LinuxKeyringError::from((&store.env, detail.as_str())))
    }
}

impl From<()> for VaultEnvConfig {
    fn from((): ()) -> Self {
        Self {
            home_dir: UserHome::current().map(PathBuf::from),
            ..Self::default()
        }
    }
}

impl From<CloudStorageQuery<'_>> for Vec<PathBuf> {
    fn from(CloudStorageQuery(provider, env): CloudStorageQuery<'_>) -> Self {
        Vec::from(LinuxCloudRoots(provider, env))
            .into_iter()
            .filter(|root| root.is_dir())
            .collect()
    }
}

impl From<PathBuf> for CreatedVaultKeyContext {
    fn from(_application_data: PathBuf) -> Self {
        Self(LinuxKeyContext {
            service: Product::KEYCHAIN_SERVICE.to_string(),
        })
    }
}

impl TryFrom<(&VaultKeyContext, &str)> for VaultKeyRead {
    type Error = String;

    fn try_from((context, vault_id): (&VaultKeyContext, &str)) -> Result<Self, String> {
        let store = LinuxCredentialStore::try_from((context.service.as_str(), vault_id))?;
        let raw = Option::<Zeroizing<Vec<u8>>>::try_from(&store)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| LOCKED.to_string())?;
        let blob = VaultKeyBlob::try_from(raw.as_slice())?;
        Self::try_from((&blob, store.vault_id))
    }
}

impl TryFrom<(&VaultKeyContext, &str)> for VaultKeyObserved {
    type Error = String;

    fn try_from((context, vault_id): (&VaultKeyContext, &str)) -> Result<Self, String> {
        let store = LinuxCredentialStore::try_from((context.service.as_str(), vault_id))?;
        let raw = match Option::<Zeroizing<Vec<u8>>>::try_from(&store) {
            Ok(Some(raw)) => raw,
            Ok(None) => return Ok(Self(None)),
            Err(
                LinuxKeyringError::Headless(_)
                | LinuxKeyringError::Unavailable(_)
                | LinuxKeyringError::LockedOrDenied(_),
            ) => return Ok(Self(None)),
            Err(error) => return Err(error.to_string()),
        };
        let blob = VaultKeyBlob::try_from(raw.as_slice())?;
        VaultKeyRead::try_from((&blob, store.vault_id)).map(|key| Self(Some(key.0)))
    }
}

impl TryFrom<usize> for GeneratedVaultKey {
    type Error = String;

    fn try_from(len: usize) -> Result<Self, String> {
        let mut key = Zeroizing::new(vec![0_u8; len]);
        SystemRandom::new()
            .fill(&mut key)
            .map_err(|_| "failed to generate Vault encryption key".to_string())?;
        Ok(Self(key))
    }
}

impl TryFrom<(&VaultKeyContext, &str, &[u8])> for VaultKeyWritten {
    type Error = String;

    fn try_from((context, vault_id, key): (&VaultKeyContext, &str, &[u8])) -> Result<Self, String> {
        let store = LinuxCredentialStore::try_from((context.service.as_str(), vault_id))?;
        let blob = VaultKeyBlob::try_from((store.vault_id, key))?;
        let encoded = Zeroizing::<Vec<u8>>::from(&blob);
        let created = Option::<Zeroizing<Vec<u8>>>::try_from(&store)
            .map_err(|error| error.to_string())?
            .is_none();
        let backends =
            Vec::<LinuxKeyringBackend>::try_from(&store.env).map_err(|error| error.to_string())?;
        let secret = LinuxSecretText::from(encoded.as_slice());
        let mut last_unavailable = None;
        let mut written = false;
        for backend in backends {
            let command = LinuxKeyringCommand::from((&store.target, backend, true));
            match LinuxKeyringOutput::try_from(LinuxKeyringProcess {
                command: &command,
                stdin_secret: Some(&secret),
            })
            .and_then(|output| <()>::try_from(&output))
            {
                Err(LinuxKeyringError::Unavailable(message)) => {
                    last_unavailable = Some(message);
                }
                Ok(()) => {
                    written = true;
                    break;
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        if !written {
            let detail =
                last_unavailable.unwrap_or_else(|| "no keyring backend available".to_string());
            return Err(LinuxKeyringError::from((&store.env, detail.as_str())).to_string());
        }
        Ok(Self(KeyWriteReceipt { created }))
    }
}
