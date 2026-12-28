#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::ffi::CString;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, symlink};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use vmux_path::{BoundedFile, FileLock, SecurePath};

use crate::account_credentials::AccountCredentialsError;

#[cfg(feature = "logging")]
pub(super) struct UnixOpenFlags(libc::c_int);

#[cfg(feature = "logging")]
impl UnixOpenFlags {
    pub(super) const NOFOLLOW_NONBLOCK: Self = Self(libc::O_NOFOLLOW | libc::O_NONBLOCK);

    pub(super) fn apply(self, options: &mut OpenOptions) {
        options.custom_flags(self.0);
    }
}

pub(super) struct UnixPath(PathBuf);

impl UnixPath {
    pub(super) fn new(path: &Path) -> Self {
        Self(path.to_path_buf())
    }

    pub(super) fn create_browser_profile_link(&self, destination: &Path) -> io::Result<()> {
        let Some(name) = self.0.file_name() else {
            return Ok(());
        };
        symlink(name, destination)
    }
}

pub(super) struct UnixFileDescriptor(libc::c_int);

impl UnixFileDescriptor {
    pub(super) fn of(file: &File) -> Self {
        Self(file.as_raw_fd())
    }

    pub(super) fn downgrade_lock_to_shared(self) -> io::Result<bool> {
        loop {
            let rc = unsafe { libc::flock(self.0, libc::LOCK_SH | libc::LOCK_NB) };
            if rc == 0 {
                return Ok(true);
            }
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(false);
            }
            return Err(error);
        }
    }
}

pub(super) struct UnixAccountFile {
    context_dir: PathBuf,
    path: PathBuf,
}

impl UnixAccountFile {
    pub(super) fn new(context_dir: &Path, path: &Path) -> Self {
        Self {
            context_dir: context_dir.to_path_buf(),
            path: path.to_path_buf(),
        }
    }

    pub(super) fn read_existing_envelope(
        &self,
    ) -> Result<Option<Vec<u8>>, AccountCredentialsError> {
        let parent = self
            .path
            .parent()
            .ok_or(AccountCredentialsError::InvalidPath)?;
        for directory in [self.context_dir.as_path(), parent] {
            match directory.symlink_metadata() {
                Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
                Ok(_) => return Err(AccountCredentialsError::SymlinkDirectory),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error.into()),
            }
        }
        match BoundedFile::read_optional_regular(&self.path, 4096) {
            Ok(envelope) => Ok(envelope),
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

    pub(super) fn acquire_lock(&self) -> Result<File, AccountCredentialsError> {
        let parent = self
            .path
            .parent()
            .ok_or(AccountCredentialsError::InvalidPath)?;
        for path in [self.context_dir.as_path(), parent] {
            if let Ok(metadata) = path.symlink_metadata()
                && (!metadata.is_dir() || metadata.file_type().is_symlink())
            {
                return Err(AccountCredentialsError::SymlinkDirectory);
            }
        }
        SecurePath::ensure_private_dir(parent)?;
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        SecurePath::apply_private_create_mode(&mut options);
        let held = options.open(&self.path)?;
        if !held.metadata()?.is_file() {
            return Err(AccountCredentialsError::InvalidLockFile);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match FileLock::try_lock_exclusive(&held) {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(AccountCredentialsError::Io(error.to_string())),
            }
        }
        Ok(held)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(super) struct DirectoryAnchor {
    directory: File,
    name: CString,
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl DirectoryAnchor {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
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

    pub(super) fn raw_fd(&self) -> libc::c_int {
        self.directory.as_raw_fd()
    }

    pub(super) fn name_ptr(&self) -> *const libc::c_char {
        self.name.as_ptr()
    }
}
