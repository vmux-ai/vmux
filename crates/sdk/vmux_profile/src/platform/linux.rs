use std::env;
use std::fs::File;
#[cfg(feature = "logging")]
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use zeroize::Zeroizing;

#[cfg(feature = "logging")]
use super::NofollowNonblockApplied;
#[cfg(feature = "logging")]
use super::unix::UnixOpenFlags;
use super::unix::{DirectoryAnchor, UnixAccountFile, UnixFileDescriptor, UnixPath};
use super::{
    AccountLock, BrowserProfileLinkCreated, CurrentRemoteApp, DataBase, ExistingAccountEnvelope,
    LockDowngradedToShared, NativeHome, RelocatedNoReplace, SafeStorageRootData,
    SafeStorageRootExistsSilently, SafeStorageRootWritten,
};
use crate::account_credentials::AccountCredentialsError;
use crate::linux_layout::LinuxProfileLayout;
use crate::linux_secrets::{
    LinuxKeyringCommand, LinuxKeyringEnvironment, LinuxKeyringError, LinuxKeyringOutput,
    LinuxKeyringTarget, LinuxSecretText,
};
use crate::safe_storage::{SafeStorageContext, SafeStorageError};
use crate::{Product, RemoteAppPaths};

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
        Self(env::var("XDG_DATA_HOME").ok())
    }
}

impl From<()> for NativeHome {
    fn from((): ()) -> Self {
        let home = vmux_path::UserHome::current()
            .and_then(|value| PathBuf::from(value).into_os_string().into_string().ok());
        Self(LinuxProfileLayout::home_for(home.as_deref()))
    }
}

impl From<PathBuf> for DataBase {
    fn from(home: PathBuf) -> Self {
        let xdg_data_home = LinuxXdgDataHome::read();
        Self(LinuxProfileLayout::data_base_for(
            xdg_data_home.0.as_deref(),
            &home,
        ))
    }
}

impl TryFrom<CurrentRemoteApp> for RemoteAppPaths {
    type Error = ();

    fn try_from(CurrentRemoteApp: CurrentRemoteApp) -> Result<Self, Self::Error> {
        let xdg_data_home = LinuxXdgDataHome::read();
        let home = vmux_path::UserHome::current()
            .and_then(|value| PathBuf::from(value).into_os_string().into_string().ok());
        let base = LinuxProfileLayout::remote_app_data_base_for(
            xdg_data_home.0.as_deref(),
            home.as_deref(),
        )
        .ok_or(())?;
        Ok(Self::at(base.join(Product::remote_data_name())))
    }
}

#[cfg(feature = "logging")]
impl From<&mut OpenOptions> for NofollowNonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        UnixOpenFlags::NOFOLLOW_NONBLOCK.apply(options);
        Self(())
    }
}

impl TryFrom<(&Path, &Path)> for BrowserProfileLinkCreated {
    type Error = io::Error;

    fn try_from((source, destination): (&Path, &Path)) -> io::Result<Self> {
        UnixPath::new(source).create_browser_profile_link(destination)?;
        Ok(Self(()))
    }
}

impl TryFrom<&File> for LockDowngradedToShared {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        UnixFileDescriptor::of(file)
            .downgrade_lock_to_shared()
            .map(Self)
    }
}

impl TryFrom<(&Path, &Path)> for RelocatedNoReplace {
    type Error = io::Error;

    fn try_from((source, target): (&Path, &Path)) -> io::Result<Self> {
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
            Ok(Self(()))
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

impl TryFrom<(&Path, &Path)> for ExistingAccountEnvelope {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, file_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        UnixAccountFile::new(context_dir, file_path)
            .read_existing_envelope()
            .map(Self)
    }
}

impl TryFrom<(&Path, &Path)> for AccountLock {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, lock_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        UnixAccountFile::new(context_dir, lock_path)
            .acquire_lock()
            .map(Self)
    }
}

impl TryFrom<(&SafeStorageContext, bool)> for SafeStorageRootData {
    type Error = SafeStorageError;

    fn try_from((context, silent): (&SafeStorageContext, bool)) -> Result<Self, Self::Error> {
        context.require_desktop_process()?;
        let target = LinuxKeyringTarget::new(ROOT_SERVICE, ROOT_ACCOUNT, ROOT_LABEL)
            .map_err(|error| SafeStorageError::KeychainDenied(error.to_string()))?;
        match LinuxKeyringClient::current().read(&target) {
            Ok(payload) => Ok(Self(payload)),
            Err(error) if silent && error.is_locked_or_unavailable() => Ok(Self(None)),
            Err(LinuxKeyringError::InvalidPayload(_)) => Err(SafeStorageError::CorruptRoot),
            Err(error) => Err(SafeStorageError::KeychainDenied(error.to_string())),
        }
    }
}

impl TryFrom<(&SafeStorageContext, &[u8])> for SafeStorageRootWritten {
    type Error = SafeStorageError;

    fn try_from((context, payload): (&SafeStorageContext, &[u8])) -> Result<Self, Self::Error> {
        context.require_desktop_process()?;
        let target = LinuxKeyringTarget::new(ROOT_SERVICE, ROOT_ACCOUNT, ROOT_LABEL)
            .map_err(|error| SafeStorageError::KeychainDenied(error.to_string()))?;
        LinuxKeyringClient::current()
            .write(&target, payload)
            .map_err(|error| SafeStorageError::KeychainDenied(error.to_string()))?;
        Ok(Self(()))
    }
}

impl From<()> for SafeStorageRootExistsSilently {
    fn from((): ()) -> Self {
        let Ok(target) = LinuxKeyringTarget::new(ROOT_SERVICE, ROOT_ACCOUNT, ROOT_LABEL) else {
            return Self(false);
        };
        Self(LinuxKeyringClient::current().exists_silently(&target))
    }
}
