#[cfg(all(feature = "ecs", any(target_os = "macos", target_os = "linux")))]
use std::ffi::CString;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
#[cfg(all(feature = "ecs", any(target_os = "macos", target_os = "linux")))]
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, symlink};
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use vmux_path::{BoundedRegular, ExclusiveFileLock, PrivateCreateMode, PrivateDirEnsured};

use crate::account_credentials::AccountCredentialsError;

#[cfg(feature = "logging")]
pub(super) struct UnixNofollowNonblock(pub(super) ());

#[cfg(feature = "logging")]
impl From<&mut OpenOptions> for UnixNofollowNonblock {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

pub(super) struct UnixBrowserProfileLink(pub(super) ());

impl TryFrom<(&Path, &Path)> for UnixBrowserProfileLink {
    type Error = io::Error;

    fn try_from((source, destination): (&Path, &Path)) -> io::Result<Self> {
        let Some(name) = source.file_name() else {
            return Ok(Self(()));
        };
        symlink(name, destination)?;
        Ok(Self(()))
    }
}

pub(super) struct UnixLockDowngraded(pub(super) bool);

impl TryFrom<&File> for UnixLockDowngraded {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        let fd = file.as_raw_fd();
        loop {
            let rc = unsafe { libc::flock(fd, libc::LOCK_SH | libc::LOCK_NB) };
            if rc == 0 {
                return Ok(Self(true));
            }
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(Self(false));
            }
            return Err(error);
        }
    }
}

pub(super) struct UnixExistingAccountEnvelope(pub(super) Option<Vec<u8>>);

impl TryFrom<(&Path, &Path)> for UnixExistingAccountEnvelope {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, path): (&Path, &Path)) -> Result<Self, Self::Error> {
        let parent = path.parent().ok_or(AccountCredentialsError::InvalidPath)?;
        for directory in [context_dir, parent] {
            match directory.symlink_metadata() {
                Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
                Ok(_) => return Err(AccountCredentialsError::SymlinkDirectory),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self(None)),
                Err(error) => return Err(error.into()),
            }
        }
        match Option::<Vec<u8>>::try_from(BoundedRegular(path, 4096)) {
            Ok(envelope) => Ok(Self(envelope)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData
                ) =>
            {
                Err(AccountCredentialsError::InvalidEnvelopeFile)
            }
            Err(error) => Err(error.into()),
        }
    }
}

pub(super) struct UnixAccountLock(pub(super) File);

impl TryFrom<(&Path, &Path)> for UnixAccountLock {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, path): (&Path, &Path)) -> Result<Self, Self::Error> {
        let parent = path.parent().ok_or(AccountCredentialsError::InvalidPath)?;
        for directory in [context_dir, parent] {
            if let Ok(metadata) = directory.symlink_metadata()
                && (!metadata.is_dir() || metadata.file_type().is_symlink())
            {
                return Err(AccountCredentialsError::SymlinkDirectory);
            }
        }
        PrivateDirEnsured::try_from(parent)?;
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let _ = PrivateCreateMode::from(&mut options);
        let held = options.open(path)?;
        if !held.metadata()?.is_file() {
            return Err(AccountCredentialsError::InvalidLockFile);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match ExclusiveFileLock::try_from(&held) {
                Ok(ExclusiveFileLock) => break,
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(AccountCredentialsError::Io(error.to_string())),
            }
        }
        Ok(Self(held))
    }
}

#[cfg(all(feature = "ecs", any(target_os = "macos", target_os = "linux")))]
pub(super) struct DirectoryAnchor {
    pub(super) directory: File,
    pub(super) name: CString,
}

#[cfg(all(feature = "ecs", any(target_os = "macos", target_os = "linux")))]
impl TryFrom<&Path> for DirectoryAnchor {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation path has no parent directory",
            )
        })?;
        let file_name = path.file_name().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation path has no final component",
            )
        })?;
        let bytes = file_name.as_bytes();
        if bytes.is_empty() || bytes.contains(&b'/') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation name must be directory-relative",
            ));
        }
        let name = CString::new(bytes).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation name contains interior nul",
            )
        })?;
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC)
            .open(parent)?;
        Ok(Self { directory, name })
    }
}
