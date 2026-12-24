use std::fs::File;
#[cfg(feature = "logging")]
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use zeroize::Zeroizing;

#[cfg(feature = "logging")]
use super::unix::UnixOpenFlags;
use super::unix::{DirectoryAnchor, UnixAccountFile, UnixFileDescriptor, UnixPath};
use super::{McpCredentialPlatform, ProfilePlatform};
use crate::account_credentials::AccountCredentialsError;
use crate::linux_layout::LinuxProfileLayout;
use crate::linux_secrets::{
    LinuxKeyringCommand, LinuxKeyringEnvironment, LinuxKeyringError, LinuxKeyringOutput,
    LinuxKeyringTarget, LinuxSecretText,
};
use crate::mcp_credentials::{McpCredentialStorageError, McpOauthCredentials};
use crate::safe_storage::{SafeStorage, SafeStorageContext, SafeStorageError, SafeStorageName};
use crate::{Product, ProfilePaths};

const ROOT_SERVICE: &str = Product::keychain_service();
const ROOT_ACCOUNT: &str = "root";
const ROOT_LABEL: &str = Product::keychain_label();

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

struct LinuxKeyringClient {
    env: LinuxKeyringEnvironment,
}

impl LinuxKeyringClient {
    fn current() -> Self {
        Self {
            env: LinuxKeyringEnvironment::from_env(),
        }
    }

    fn read(
        &self,
        target: &LinuxKeyringTarget,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, LinuxKeyringError> {
        let backends = self.env.planned_backends()?;
        let mut last_unavailable = None;
        for backend in backends {
            let command = target.lookup_command(backend);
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

    fn write(&self, target: &LinuxKeyringTarget, payload: &[u8]) -> Result<(), LinuxKeyringError> {
        let backends = self.env.planned_backends()?;
        let secret = LinuxSecretText::from(payload);
        let mut last_unavailable = None;
        for backend in backends {
            let command = target.store_command(backend);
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

    fn exists_silently(&self, target: &LinuxKeyringTarget) -> bool {
        let Ok(backends) = self.env.planned_backends() else {
            return false;
        };
        for backend in backends {
            if let Some(command) = target.search_command(backend)
                && let Ok(output) = (LinuxKeyringProcess { command: &command }).execute(None)
            {
                return output.parse_search_exists();
            }
        }
        false
    }
}

struct LinuxXdgDataHome(Option<String>);

impl LinuxXdgDataHome {
    fn read() -> Self {
        Self(std::env::var("XDG_DATA_HOME").ok())
    }
}

pub(crate) struct Platform;

impl ProfilePlatform for Platform {
    fn native_home() -> PathBuf {
        let home = vmux_path::UserHome::current()
            .and_then(|value| PathBuf::from(value).into_os_string().into_string().ok());
        LinuxProfileLayout::home_for(home.as_deref())
    }

    fn data_base(home: PathBuf) -> PathBuf {
        let xdg_data_home = LinuxXdgDataHome::read();
        LinuxProfileLayout::data_base_for(xdg_data_home.0.as_deref(), &home)
    }

    fn remote_app_data_base() -> Option<PathBuf> {
        let xdg_data_home = LinuxXdgDataHome::read();
        let home = vmux_path::UserHome::current()
            .and_then(|value| PathBuf::from(value).into_os_string().into_string().ok());
        LinuxProfileLayout::remote_app_data_base_for(xdg_data_home.0.as_deref(), home.as_deref())
    }

    #[cfg(feature = "logging")]
    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        UnixOpenFlags::NOFOLLOW_NONBLOCK.apply(options);
    }

    fn create_browser_profile_link(source: &Path, destination: &Path) -> io::Result<()> {
        UnixPath::new(source).create_browser_profile_link(destination)
    }

    fn downgrade_lock_to_shared(file: &File) -> io::Result<bool> {
        UnixFileDescriptor::of(file).downgrade_lock_to_shared()
    }

    fn relocate_no_replace(source: &Path, target: &Path) -> io::Result<()> {
        let source = DirectoryAnchor::open(source)?;
        let target = DirectoryAnchor::open(target)?;
        let status = unsafe {
            libc::renameat2(
                source.raw_fd(),
                source.name_ptr(),
                target.raw_fd(),
                target.name_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn read_existing_account_envelope(
        context_dir: &Path,
        file_path: &Path,
    ) -> Result<Option<Vec<u8>>, AccountCredentialsError> {
        UnixAccountFile::new(context_dir, file_path).read_existing_envelope()
    }

    fn acquire_account_lock(
        context_dir: &Path,
        lock_path: &Path,
    ) -> Result<File, AccountCredentialsError> {
        UnixAccountFile::new(context_dir, lock_path).acquire_lock()
    }

    fn read_safe_storage_root(
        context: &SafeStorageContext,
        silent: bool,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        context.require_desktop_process()?;
        let target = LinuxKeyringTarget::new(ROOT_SERVICE, ROOT_ACCOUNT, ROOT_LABEL)
            .map_err(|error| SafeStorageError::KeychainDenied(error.to_string()))?;
        match LinuxKeyringClient::current().read(&target) {
            Ok(payload) => Ok(payload),
            Err(error) if silent && error.is_locked_or_unavailable() => Ok(None),
            Err(LinuxKeyringError::InvalidPayload(_)) => Err(SafeStorageError::CorruptRoot),
            Err(error) => Err(SafeStorageError::KeychainDenied(error.to_string())),
        }
    }

    fn write_safe_storage_root(
        context: &SafeStorageContext,
        payload: &[u8],
    ) -> Result<(), SafeStorageError> {
        context.require_desktop_process()?;
        let target = LinuxKeyringTarget::new(ROOT_SERVICE, ROOT_ACCOUNT, ROOT_LABEL)
            .map_err(|error| SafeStorageError::KeychainDenied(error.to_string()))?;
        LinuxKeyringClient::current()
            .write(&target, payload)
            .map_err(|error| SafeStorageError::KeychainDenied(error.to_string()))
    }

    fn safe_storage_root_exists_silently() -> bool {
        let Ok(target) = LinuxKeyringTarget::new(ROOT_SERVICE, ROOT_ACCOUNT, ROOT_LABEL) else {
            return false;
        };
        LinuxKeyringClient::current().exists_silently(&target)
    }
}

impl McpCredentialPlatform for Platform {
    type Backend = SafeStorageContext;

    fn create_backend(paths: &ProfilePaths) -> Self::Backend {
        SafeStorageContext::at(paths.application_data())
    }

    fn load_account(
        backend: &Self::Backend,
        _paths: &ProfilePaths,
        account: &str,
    ) -> Result<Option<McpOauthCredentials>, McpCredentialStorageError> {
        let file = backend.protected_file(
            PathBuf::from("mcp").join(format!("{}.bin", SafeStorageName::of(account))),
        );
        let Some(envelope) = file.read()? else {
            return Ok(None);
        };
        let plaintext = SafeStorage::open_mcp(backend, account, &envelope)?;
        McpOauthCredentials::try_from(plaintext.as_slice()).map(Some)
    }

    fn store_account(
        backend: &Self::Backend,
        _paths: &ProfilePaths,
        account: &str,
        bytes: &[u8],
    ) -> Result<(), McpCredentialStorageError> {
        McpOauthCredentials::try_from(bytes)?;
        let file = backend.protected_file(
            PathBuf::from("mcp").join(format!("{}.bin", SafeStorageName::of(account))),
        );
        let envelope = SafeStorage::seal_mcp(backend, account, bytes)?;
        file.write(&envelope)
            .map_err(McpCredentialStorageError::from)
    }

    fn remove_account(
        backend: &Self::Backend,
        _paths: &ProfilePaths,
        account: &str,
    ) -> Result<(), McpCredentialStorageError> {
        backend
            .protected_file(
                PathBuf::from("mcp").join(format!("{}.bin", SafeStorageName::of(account))),
            )
            .remove()
            .map_err(McpCredentialStorageError::from)
    }
}
