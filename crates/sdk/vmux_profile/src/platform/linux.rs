use std::env;
use std::fs::File;
#[cfg(feature = "logging")]
use std::fs::OpenOptions;
use std::io::{self, Write};
#[cfg(feature = "ecs")]
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use zeroize::Zeroizing;

#[cfg(feature = "logging")]
use super::NofollowNonblockApplied;
#[cfg(feature = "ecs")]
use super::RelocatedNoReplace;
#[cfg(feature = "ecs")]
use super::unix::DirectoryAnchor;
#[cfg(feature = "logging")]
use super::unix::UnixNofollowNonblock;
use super::unix::{
    UnixAccountLock, UnixBrowserProfileLink, UnixExistingAccountEnvelope, UnixLockDowngraded,
};
use super::{
    AccountLock, BrowserProfileLinkCreated, CurrentRemoteApp, DataBase, ExistingAccountEnvelope,
    LockDowngradedToShared, NativeHome, SafeStorageRootData, SafeStorageRootExistsSilently,
    SafeStorageRootWritten,
};
use crate::account_credentials::AccountCredentialsError;
use crate::linux_layout::{LinuxDataBase, LinuxHomeDir, LinuxRemoteAppDataBase};
use crate::linux_secrets::{
    LinuxKeyringBackend, LinuxKeyringCommand, LinuxKeyringEnvironment, LinuxKeyringError,
    LinuxKeyringOutput, LinuxKeyringSearchCommand, LinuxKeyringSearchFound, LinuxKeyringTarget,
    LinuxSecretText,
};
use crate::safe_storage::{SafeStorageContext, SafeStorageError};
use crate::{Product, RemoteAppPaths};

const ROOT_SERVICE: &str = Product::KEYCHAIN_SERVICE;
const ROOT_ACCOUNT: &str = "root";
const ROOT_LABEL: &str = Product::KEYCHAIN_LABEL;

#[derive(Clone, Copy)]
struct LinuxKeyringCommandRun<'a>(&'a LinuxKeyringCommand, Option<&'a LinuxSecretText>);

impl TryFrom<LinuxKeyringCommandRun<'_>> for LinuxKeyringOutput {
    type Error = LinuxKeyringError;

    fn try_from(run: LinuxKeyringCommandRun<'_>) -> Result<Self, Self::Error> {
        let (command, stdin_secret) = (run.0, run.1);
        let mut child = Command::new(command.program)
            .args(&command.args)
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
                        command.program
                    ))
                } else {
                    LinuxKeyringError::LockedOrDenied(format!(
                        "failed to spawn {}: {error}",
                        command.program
                    ))
                }
            })?;
        if let Some(secret) = stdin_secret {
            let Some(mut stdin) = child.stdin.take() else {
                return Err(LinuxKeyringError::LockedOrDenied(format!(
                    "failed to open stdin for {}",
                    command.program
                )));
            };
            stdin
                .write_all(secret.as_ref().as_bytes())
                .and_then(|()| stdin.write_all(b"\n"))
                .map_err(|error| {
                    LinuxKeyringError::LockedOrDenied(format!(
                        "failed to write secret to {}: {error}",
                        command.program
                    ))
                })?;
        }
        let output = child.wait_with_output().map_err(|error| {
            LinuxKeyringError::LockedOrDenied(format!(
                "failed waiting for {}: {error}",
                command.program
            ))
        })?;
        let stdout_bytes = Zeroizing::new(output.stdout);
        Ok(Self {
            backend: command.backend,
            status_code: output.status.code(),
            stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

struct LinuxKeyringClient {
    env: LinuxKeyringEnvironment,
}

impl Default for LinuxKeyringClient {
    fn default() -> Self {
        Self {
            env: LinuxKeyringEnvironment::from(()),
        }
    }
}

#[derive(Clone, Copy)]
struct LinuxKeyringRead<'a>(&'a LinuxKeyringClient, &'a LinuxKeyringTarget);

impl TryFrom<LinuxKeyringRead<'_>> for Option<Zeroizing<Vec<u8>>> {
    type Error = LinuxKeyringError;

    fn try_from(read: LinuxKeyringRead<'_>) -> Result<Self, Self::Error> {
        let (client, target) = (read.0, read.1);
        let backends = Vec::<LinuxKeyringBackend>::try_from(&client.env)?;
        let mut last_unavailable = None;
        for backend in backends {
            let command = LinuxKeyringCommand::from((target, backend));
            match LinuxKeyringOutput::try_from(LinuxKeyringCommandRun(&command, None))
                .and_then(|output| Self::try_from(&output))
            {
                Err(LinuxKeyringError::Unavailable(message)) => last_unavailable = Some(message),
                result => return result,
            }
        }
        let detail = last_unavailable.unwrap_or_else(|| "no keyring backend available".to_string());
        Err(LinuxKeyringError::from((&client.env, detail.as_str())))
    }
}

#[derive(Clone, Copy)]
struct LinuxKeyringWrite<'a>(&'a LinuxKeyringClient, &'a LinuxKeyringTarget, &'a [u8]);

impl TryFrom<LinuxKeyringWrite<'_>> for () {
    type Error = LinuxKeyringError;

    fn try_from(write: LinuxKeyringWrite<'_>) -> Result<Self, Self::Error> {
        let (client, target, payload) = (write.0, write.1, write.2);
        let backends = Vec::<LinuxKeyringBackend>::try_from(&client.env)?;
        let secret = LinuxSecretText::from(payload);
        let mut last_unavailable = None;
        for backend in backends {
            let command = LinuxKeyringCommand::from((target, backend, true));
            match LinuxKeyringOutput::try_from(LinuxKeyringCommandRun(&command, Some(&secret)))
                .and_then(|output| <()>::try_from(&output))
            {
                Err(LinuxKeyringError::Unavailable(message)) => last_unavailable = Some(message),
                result => return result,
            }
        }
        let detail = last_unavailable.unwrap_or_else(|| "no keyring backend available".to_string());
        Err(LinuxKeyringError::from((&client.env, detail.as_str())))
    }
}

#[derive(Clone, Copy)]
struct LinuxKeyringSearch<'a>(&'a LinuxKeyringClient, &'a LinuxKeyringTarget);

impl From<LinuxKeyringSearch<'_>> for bool {
    fn from(search: LinuxKeyringSearch<'_>) -> Self {
        let (client, target) = (search.0, search.1);
        let Ok(backends) = Vec::<LinuxKeyringBackend>::try_from(&client.env) else {
            return false;
        };
        for backend in backends {
            if let Some(command) = LinuxKeyringSearchCommand::from((target, backend)).0
                && let Ok(output) =
                    LinuxKeyringOutput::try_from(LinuxKeyringCommandRun(&command, None))
            {
                return LinuxKeyringSearchFound::from(&output).0;
            }
        }
        false
    }
}

struct LinuxXdgDataHome(Option<String>);

impl Default for LinuxXdgDataHome {
    fn default() -> Self {
        Self(env::var("XDG_DATA_HOME").ok())
    }
}

impl From<()> for NativeHome {
    fn from((): ()) -> Self {
        let home = vmux_path::UserHome::try_from(())
            .ok()
            .and_then(|value| PathBuf::from(value).into_os_string().into_string().ok());
        Self(PathBuf::from(LinuxHomeDir(home.as_deref())))
    }
}

impl From<DataBase<'_>> for PathBuf {
    fn from(home: DataBase<'_>) -> Self {
        let xdg_data_home = LinuxXdgDataHome::default();
        Self::from(LinuxDataBase(xdg_data_home.0.as_deref(), home.0))
    }
}

impl TryFrom<CurrentRemoteApp> for RemoteAppPaths {
    type Error = ();

    fn try_from(CurrentRemoteApp: CurrentRemoteApp) -> Result<Self, Self::Error> {
        let xdg_data_home = LinuxXdgDataHome::default();
        let home = vmux_path::UserHome::try_from(())
            .ok()
            .and_then(|value| PathBuf::from(value).into_os_string().into_string().ok());
        let base = Option::<PathBuf>::from(LinuxRemoteAppDataBase(
            xdg_data_home.0.as_deref(),
            home.as_deref(),
        ))
        .ok_or(())?;
        Ok(Self::from(base.join(Product::REMOTE_DATA_NAME)))
    }
}

#[cfg(feature = "logging")]
impl From<&mut OpenOptions> for NofollowNonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        let _ = UnixNofollowNonblock::from(options);
        Self(())
    }
}

impl TryFrom<(&Path, &Path)> for BrowserProfileLinkCreated {
    type Error = io::Error;

    fn try_from((source, destination): (&Path, &Path)) -> io::Result<Self> {
        UnixBrowserProfileLink::try_from((source, destination)).map(|_| Self(()))
    }
}

impl TryFrom<&File> for LockDowngradedToShared {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        UnixLockDowngraded::try_from(file).map(|downgraded| Self(downgraded.0))
    }
}

#[cfg(feature = "ecs")]
impl TryFrom<(&Path, &Path)> for RelocatedNoReplace {
    type Error = io::Error;

    fn try_from((source, target): (&Path, &Path)) -> io::Result<Self> {
        let source = DirectoryAnchor::try_from(source)?;
        let target = DirectoryAnchor::try_from(target)?;
        let status = unsafe {
            libc::renameat2(
                source.directory.as_raw_fd(),
                source.name.as_ptr(),
                target.directory.as_raw_fd(),
                target.name.as_ptr(),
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
        UnixExistingAccountEnvelope::try_from((context_dir, file_path))
            .map(|envelope| Self(envelope.0))
    }
}

impl TryFrom<(&Path, &Path)> for AccountLock {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, lock_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        UnixAccountLock::try_from((context_dir, lock_path)).map(|lock| Self(lock.0))
    }
}

impl TryFrom<(&SafeStorageContext, bool)> for SafeStorageRootData {
    type Error = SafeStorageError;

    fn try_from((context, silent): (&SafeStorageContext, bool)) -> Result<Self, Self::Error> {
        <()>::try_from(context)?;
        let target = LinuxKeyringTarget::try_from((ROOT_SERVICE, ROOT_ACCOUNT, ROOT_LABEL))
            .map_err(|error| SafeStorageError::KeychainDenied(error.to_string()))?;
        let client = LinuxKeyringClient::default();
        match Option::<Zeroizing<Vec<u8>>>::try_from(LinuxKeyringRead(&client, &target)) {
            Ok(payload) => Ok(Self(payload)),
            Err(
                LinuxKeyringError::Headless(_)
                | LinuxKeyringError::Unavailable(_)
                | LinuxKeyringError::LockedOrDenied(_),
            ) if silent => Ok(Self(None)),
            Err(LinuxKeyringError::InvalidPayload(_)) => Err(SafeStorageError::CorruptRoot),
            Err(error) => Err(SafeStorageError::KeychainDenied(error.to_string())),
        }
    }
}

impl TryFrom<(&SafeStorageContext, &[u8])> for SafeStorageRootWritten {
    type Error = SafeStorageError;

    fn try_from((context, payload): (&SafeStorageContext, &[u8])) -> Result<Self, Self::Error> {
        <()>::try_from(context)?;
        let target = LinuxKeyringTarget::try_from((ROOT_SERVICE, ROOT_ACCOUNT, ROOT_LABEL))
            .map_err(|error| SafeStorageError::KeychainDenied(error.to_string()))?;
        let client = LinuxKeyringClient::default();
        <()>::try_from(LinuxKeyringWrite(&client, &target, payload))
            .map_err(|error| SafeStorageError::KeychainDenied(error.to_string()))?;
        Ok(Self(()))
    }
}

impl From<()> for SafeStorageRootExistsSilently {
    fn from((): ()) -> Self {
        let Ok(target) = LinuxKeyringTarget::try_from((ROOT_SERVICE, ROOT_ACCOUNT, ROOT_LABEL))
        else {
            return Self(false);
        };
        let client = LinuxKeyringClient::default();
        Self(bool::from(LinuxKeyringSearch(&client, &target)))
    }
}
